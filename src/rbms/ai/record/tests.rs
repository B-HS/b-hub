//! What the features work out, compared with the original.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use strum::IntoEnumIterator;

use super::{
    Notice, compare_texts,
    goal::{self, BuiltPlan, Goal, GoalContext, GoalParams, GoalState, GoalView, Plan},
    practice_folder::{self, NewPracticeFolder, PracticeSource, Resolved, SourceKind, Suggestion, describe_weakness, pick_charts},
    progress::{Candidate, FeaturesOfCharts, TableProgress},
    recommend::{self, Built, Recommendation, TableQuery},
    record_query::{AskedQuestion, Search},
    weekly::{self, PlayRow, PriorRow, Review, Week, WeekQuery},
};
use crate::{
    golden,
    javascript::json,
    rbms::{
        ai::{Language, testing::assert_original},
        analysis::{
            pattern_tags::PatternTag,
            weakness_key::WeaknessKey,
            weakness_profile::{ProfilePlay, WeaknessProfile},
        },
        extract::parse,
        rating::lamp_name,
        score::play::Lamp,
        table::{Table, TableEntry, TableRecord, TableRecords},
        trace::StoredFeatures,
    },
    time::Timestamp,
};

/// The moment at which the original worked these out.
const NOW: i64 = 1_793_804_400_000;
const DAY_MS: i64 = 86_400_000;
const PROFILES: &str = include_str!("../../../../tools/compare/golden/rbms/analysis-weakness-profile.json");
const SUMMARIES: &str = include_str!("../../../../tools/compare/golden/rbms/analysis-trace-summary.json");

/// What the original knew about a player.
struct World {
    records: TableRecords,
    features: FeaturesOfCharts,
    profile: WeaknessProfile,
}

/// One of the tables that the original was given.
pub fn table_of_golden(name: &str) -> Table {
    #[derive(Deserialize)]
    struct Entry {
        md5: String,
        level: String,
        title: String,
        artist: String,
    }

    let tables = golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-record-tables.json"));
    let (_, table) = tables.into_iter().find(|(known, _)| known == name).unwrap();
    let entries: Vec<Entry> = serde_json::from_value(table["entries"].clone()).unwrap();
    let entries = entries.into_iter().map(|Entry { md5, level, title, artist }| TableEntry {
        md5,
        level,
        title,
        artist,
        ..TableEntry::default()
    });
    let mut read = Table::for_tests(table["id"].as_str().unwrap(), table["symbol"].as_str().unwrap(), entries.collect());
    read.name = table["name"].as_str().unwrap_or_default().to_owned();
    read.levels = serde_json::from_value(table["levels"].clone()).unwrap();
    read
}

fn profile_of(number: &Value, changes: &Value) -> WeaknessProfile {
    let number = usize::try_from(number.as_u64().unwrap()).unwrap();
    let mut profile = golden::cases(PROFILES).swap_remove(number).1["profile"].clone();
    for (name, part) in changes.as_object().unwrap() {
        profile[name] = part.clone();
    }
    serde_json::from_value(profile).unwrap()
}

impl World {
    fn read(world: &Value) -> Self {
        #[derive(Deserialize)]
        struct Record {
            clear: Lamp,
            assist_grade: i8,
            ex_score: i32,
            minbp: i32,
            max_combo: i32,
            total_notes: i32,
            played_at: i64,
            scratch_auto: bool,
        }

        let records: HashMap<String, Record> = serde_json::from_value(world["records"].clone()).unwrap();
        let records = records.into_iter().map(|(md5, record)| {
            let record = TableRecord {
                clear: lamp_name(record.clear.id()),
                assist_grade: record.assist_grade,
                ex_score: record.ex_score,
                minbp: record.minbp,
                max_combo: record.max_combo,
                total_notes: record.total_notes,
                played_at: record.played_at,
                scratch_auto: record.scratch_auto,
            };
            (md5, record)
        });
        let features = world["features"].as_object().into_iter().flatten().map(|(md5, stored)| {
            let stored = StoredFeatures {
                features: stored["features"].clone(),
                is_stale: stored["isStale"] == true,
            };
            (md5.clone(), stored.into())
        });
        Self {
            records: TableRecords {
                table_id: String::new(),
                records: records.collect(),
            },
            features: features.collect(),
            profile: match &world["profile"] {
                Value::Null => profile_of(&json!(0), &json!({})),
                profile => profile_of(&profile["number"], &profile["changes"]),
            },
        }
    }

    fn all() -> Vec<Self> {
        let worlds = golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-record-worlds.json"));
        worlds.iter().map(|(_, world)| Self::read(world)).collect()
    }

    fn context<'a>(&self, table: &'a Table) -> GoalContext<'a> {
        GoalContext {
            progress: TableProgress::of(table, &self.records),
            now: NOW,
            profile: Some(self.profile.clone()),
            features: self.features.clone(),
        }
    }
}

fn number(world: &Value) -> usize {
    usize::try_from(world.as_u64().unwrap()).unwrap()
}

fn text(value: impl Serialize) -> String {
    json::to_string(&json!(value))
}

fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

fn assert_sent(run: &Value, subject: &str, digest: &Value, notice: Option<Notice>, case: &Value) {
    if notice.is_some() {
        assert_eq!(*run, Value::Null, "{case}");
    } else {
        assert_eq!(
            (subject, text(digest)),
            (run["subject"].as_str().unwrap(), run["digest"].as_str().unwrap().to_owned()),
            "{case}"
        );
    }
}

#[test]
fn asks_like_the_original() {
    for language in Language::iter() {
        assert_original::<Recommendation>(&recommend::feature(language), language);
        assert_original::<Suggestion>(&practice_folder::feature(language), language);
        assert_original::<Plan>(&goal::feature(language), language);
        assert_original::<Review>(&weekly::feature(language), language);
    }
}

#[test]
fn puts_texts_in_the_order_of_the_original() {
    let table: Vec<TableEntry> = serde_json::from_str(include_str!("../../../../assets/rbms/tables/insane1/data.json")).unwrap();
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-record-order.json")) {
        let sorted: Vec<String> = if input["texts"].is_array() {
            let mut texts: Vec<String> = read(&input["texts"]);
            texts.sort_by(|left, right| compare_texts(left, right));
            texts
        } else {
            let mut entries: Vec<_> = table.iter().collect();
            entries.sort_by(|left, right| compare_texts(&left.title, &right.title).then_with(|| compare_texts(&left.md5, &right.md5)));
            entries.into_iter().map(|entry| entry.md5.clone()).collect()
        };
        assert_eq!(json!(sorted), output);
    }
}

#[test]
fn recommends_like_the_original() {
    let (table, worlds) = (table_of_golden("progress"), World::all());
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-recommend.json")) {
        let world = &worlds[number(&input["world"])];
        let limit = input["limit"].as_u64().map_or(40, |limit| usize::try_from(limit).unwrap());
        let progress = TableProgress::of(&table, &world.records);
        let built = Built::of(&progress, &world.profile, &world.features, limit);
        assert_eq!(text(&built.digest), output["digest"], "{input}");
        if output["view"].is_string() {
            assert_eq!(text(&built.view), output["view"], "{input}");
        }
    }
}

#[test]
fn keeps_the_picks_that_the_original_keeps() {
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-recommend-answer.json")) {
        let refined = recommend::refine(read(&input["output"]), &input["digest"]);
        assert_eq!(text(refined), output, "{input}");
    }
}

/// Picks the charts of a source as the server does it with a database.
fn resolve(source: &Value, table: &Table, world: &World) -> Resolved {
    let progress = TableProgress::of(table, &world.records);
    let limit_nps = world.profile.density.limit_nps_ex;
    let pool = progress.practice_pool();
    let (tag, focus_key): (Option<PatternTag>, Option<WeaknessKey>) = (read(&source["tag"]), read(&source["focus_key"]));
    let picked = |key, limit_nps| pick_charts(&pool, key, &world.features, limit_nps);
    let candidates = match (tag, focus_key) {
        (Some(tag), _) => picked(WeaknessKey::Tag(tag), None),
        (_, Some(key)) => picked(key, limit_nps),
        _ => Built::of(&progress, &world.profile, &world.features, 60).into_candidates(),
    };
    let weakness = focus_key.and_then(|key| world.profile.weaknesses.iter().find(|item| item.key == key));
    let has_layouts = pool.iter().any(|chart| world.features.contains_key(&chart.entry.md5));
    Resolved {
        kind: source["source"].as_str().unwrap().parse().unwrap(),
        table_id: table.id.clone(),
        tag,
        goal_id: None,
        focus_key,
        weakness: weakness.map_or_default(describe_weakness),
        label: String::new(),
        candidates,
        needs_patterns: (tag.is_some() || focus_key.is_some()) && !has_layouts,
    }
}

#[test]
fn picks_the_charts_of_a_folder_like_the_original() {
    let (table, worlds) = (table_of_golden("progress"), World::all());
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-practice.json")) {
        let resolved = resolve(&input["source"], &table, &worlds[number(&input["world"])]);
        assert_eq!(text(&resolved.candidates), output["candidates"], "{input}");
        assert_eq!(json!(resolved.notice()), output["notice"], "{input}");
        assert_sent(
            &output["run"],
            &resolved.subject_key(),
            &resolved.digest(),
            resolved.notice(),
            &input,
        );
    }
}

#[test]
fn keeps_the_items_that_the_original_keeps() {
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-practice-answer.json")) {
        let candidates = input["candidates"].as_array().unwrap().iter();
        let candidates: HashSet<String> = candidates.map(|candidate| candidate["md5"].as_str().unwrap().to_owned()).collect();
        let source: SourceKind = input["source"].as_str().unwrap().parse().unwrap();
        let language: Language = input["language"].as_str().unwrap().parse().unwrap();
        let refined = practice_folder::refine(read(&input["output"]), &candidates, source, language);
        assert_eq!(text(refined), output, "{input}");
    }
}

#[test]
fn names_a_folder_like_the_original() {
    let (table, worlds) = (table_of_golden("progress"), World::all());
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-practice-store.json")) {
        let resolved = resolve(&input, &table, &worlds[0]);
        let folder: NewPracticeFolder = read(&input);
        let (name, description, items) = (folder.name(), folder.description(), folder.items(&resolved.candidates));
        assert_eq!(json!({ "name": name, "description": description }), output["folder"], "{input}");
        assert_eq!(resolved.preview_hash(&name, &description, &items), output["hash"], "{input}");
        let items = items
            .iter()
            .map(|item| json!({ "md5": item.md5, "title": item.title, "artist": item.artist, "note": item.note }));
        assert_eq!(items.collect::<Value>(), output["items"], "{input}");
    }
}

fn goal_of(params: &Value) -> GoalParams {
    GoalParams::from_stored(params["kind"].as_str().unwrap(), params).unwrap()
}

#[test]
fn follows_goals_like_the_original() {
    let (table, worlds) = (table_of_golden("progress"), World::all());
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-goal.json")) {
        let world = &worlds[number(&input["world"])];
        let goal = Goal {
            id: "aig_1".to_owned(),
            params: goal_of(&input["params"]),
            created_at: 5,
        };
        let state = world.context(&table).state_of(&goal.params);
        let (progress, charts) = state.map_or_else(Default::default, |GoalState { progress, remaining }| (Some(progress), remaining));
        let all: Vec<_> = charts.iter().map(|chart| Candidate::of(chart, &world.features)).collect();
        let folder = json!({
            "tableId": goal.params.table(),
            "label": progress.as_ref().map_or_else(|| "".into(), |progress| json!(progress)["label"].clone()),
            "candidates": all,
        });
        assert_eq!(text(folder), output["folder"], "{input}");
        let BuiltPlan { remaining, digest, notice } = BuiltPlan::of(&goal.params, progress.as_ref(), all.into_iter().take(20).collect());
        assert_eq!(text(&remaining), output["remaining"], "{input}");
        assert_eq!(json!(notice), output["notice"], "{input}");
        assert_sent(&output["run"], "goal:aig_1", &digest, notice, &input);
        assert_eq!(text(GoalView::of(goal, progress)), output["goal"], "{input}");
    }
}

#[test]
fn accepts_the_goals_that_the_original_accepts() {
    let (table, worlds) = (table_of_golden("progress"), World::all());
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-goal-check.json")) {
        let mut params = input["params"].clone();
        params["baseline"] = Value::Null;
        // Shorter hashes than those of real charts stand for some that are not there.
        if let Some(md5) = params["md5"].as_str() {
            params["md5"] = format!("{md5:0>32}").replace(|char: char| !char.is_ascii_hexdigit(), "f").into();
        }
        let mut table = table_of_golden("progress");
        table.entries.last_mut().unwrap().md5 = format!("{:0>32}", "ffff");
        let goal = goal_of(&params);
        let checked = goal
            .check_table(&table)
            .and_then(|()| goal.start(&worlds[number(&input["world"])].profile));
        let checked = match checked {
            Ok(goal) => json!({ "params": text(goal) }),
            Err(error) => json!({
                "reason": error.reason(),
                "field": error.field(),
            }),
        };
        if output["params"].is_string() && input["params"]["md5"] == "ffff" {
            assert!(checked["params"].is_string());
            continue;
        }
        assert_eq!(checked, output, "{input}");
    }
    assert_eq!(table.entries.last().unwrap().md5, "ffff");
}

#[test]
fn keeps_the_steps_that_the_original_keeps() {
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-goal-answer.json")) {
        assert_eq!(text(goal::refine(read(&input["output"]), &input["digest"])), output, "{input}");
    }
}

#[test]
fn finds_weeks_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-week-start.json")) {
        let now = Timestamp::from_millis(input["now"].as_i64().unwrap()).unwrap();
        let start = weekly::find_week(input["week"].as_str(), now).map(weekly::start_of);
        assert_eq!(json!(start), output, "{input}");
    }
}

fn levels_of(input: &Value) -> HashMap<String, String> {
    read(&input["levels"])
}

#[test]
fn sums_up_weeks_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-weekly.json")) {
        let (rows, priors): (Vec<PlayRow>, Vec<PriorRow>) = (read(&input["rows"]), read(&input["priors"]));
        assert_eq!(
            text(weekly::summarize(&rows, &priors, &levels_of(&input))),
            output["summary"],
            "{input}"
        );
        let training = weekly::Training::of(&rows, input["created"].as_i64().unwrap());
        assert_eq!(text(training), output["training"], "{input}");
    }
}

#[test]
fn tells_the_ai_the_same_of_a_week() {
    let summaries: Vec<Value> = golden::cases(SUMMARIES).into_iter().map(|(_, output)| output).collect();
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-weekly-digest.json")) {
        let (plays, _) = golden::cases(PROFILES).swap_remove(number(&input["profile"]));
        let plays = plays["plays"].as_array().unwrap().iter().map(|play| {
            let mut play = play.clone();
            play["summary"] = summaries[number(&play["run"])].clone();
            read(&play)
        });
        let plays: Vec<ProfilePlay> = plays.collect();
        let keys = input["keys"].as_array().unwrap().iter().map(|key| {
            json!({
                "key": key, "value": -0.05, "unit": "ex_residual", "evidence": "strong", "sample_level": "low", "notes": 400, "charts": 6,
                "plays": 8, "severity": 0.1, "trend_delta": null, "kind": key.as_str().unwrap().split(':').next(), "label_tags": [],
                "selectable_for_folder": true, "training_kinds": [],
            })
        });
        let mut weaknesses = profile_of(&json!(0), &json!({ "weaknesses": keys.collect::<Value>() })).weaknesses;
        weaknesses.truncate(3);

        let now = Timestamp::from_millis(input["now"].as_i64().unwrap()).unwrap();
        let monday = weekly::find_week(None, now).unwrap();
        let (rows, priors): (Vec<PlayRow>, Vec<PriorRow>) = (read(&input["week"]["rows"]), read(&input["week"]["priors"]));
        let focus = if weaknesses.is_empty() {
            Vec::new()
        } else {
            weekly::measure_focus(&weaknesses, plays, weekly::start_of(monday), 1)
        };
        let built = weekly::Built {
            week: Week::of(monday, now),
            current: weekly::summarize(&rows, &priors, &levels_of(&input)),
            previous: weekly::summarize(&[], &[], &HashMap::new()),
            training: weekly::Training::of(&rows, 2),
            focus,
        };
        assert_sent(&output, &weekly::subject_key(monday), &built.digest(), built.notice(), &input);
    }
    assert_eq!(DAY_MS, super::DAY_MS);
}

#[test]
fn keeps_the_highlights_that_the_original_keeps() {
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-weekly-answer.json")) {
        assert_eq!(text(weekly::refine(read(&input["output"]), &input["digest"])), output, "{input}");
    }
}

/// Leaves out what is missing, as the original does.
fn without_nulls(mut value: Value) -> Value {
    if let Value::Object(fields) = &mut value {
        fields.retain(|_, field| !field.is_null());
    }
    value
}

#[test]
fn reads_bodies_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-record-input.json")) {
        let body = input["body"].to_string();
        let body = body.as_bytes();
        let source = || parse::<PracticeSource>(body).map(|source| without_nulls(json!(source)));
        let found = match input["schema"].as_str().unwrap() {
            "aiTableQuerySchema" => parse(body).map(|TableQuery { table }| without_nulls(json!({ "table": table }))),
            "aiWeekQuerySchema" => parse(body).map(|WeekQuery { week }| without_nulls(json!({ "week": week }))),
            "aiGoalParamsSchema" => GoalParams::read(body).map(|goal| without_nulls(json!(goal))),
            "aiPracticeSourceSchema" => source(),
            "aiPracticeFolderCreateSchema" => source().and_then(|mut source| {
                let folder: NewPracticeFolder = parse(body)?;
                if let (Value::Object(source), Value::Object(folder)) = (&mut source, json!(folder)) {
                    source.extend(folder);
                }
                Ok(source)
            }),
            "aiRecordQueryAskSchema" => parse(body).map(|AskedQuestion { question }| json!({ "question": question })),
            "aiRecordQueryRunSchema" => parse::<Search>(body).map(|search| json!(search)),
            schema => panic!("{schema}"),
        };
        let found = match found {
            Ok(data) => json!({ "data": data }),
            Err(error) => json!({ "field": error.field() }),
        };
        assert_eq!(text(found), text(output), "{input}");
    }
}
