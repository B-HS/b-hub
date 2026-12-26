use serde_json::{Value, json};

use super::*;
use crate::{
    golden,
    javascript::json,
    rbms::{
        ai::{record::tests::table_of_golden, testing::assert_original},
        score::play::Arrangement,
        testing::read,
    },
};
use strum::IntoEnumIterator;

#[test]
fn asks_like_the_original() {
    for language in Language::iter() {
        assert_original::<Translation>(&feature(language), language);
    }
}

#[test]
fn knows_the_names_of_the_game() {
    assert!((0..).zip(LAMPS).all(|(id, name)| lamp_name(id) == name));
    assert!((0..).zip(GAUGES).all(|(id, name)| json!(Gauge::from_id(id)) == name));
    assert!(ARRANGEMENTS.iter().all(|name| name.parse::<Arrangement>().is_ok()));
    let grades = LAMPS
        .iter()
        .position(|name| *name == "LightAssistEasy")
        .and_then(|lamp| i8::try_from(lamp).ok());
    assert_eq!(grades, Some(Lamp::LightAssistEasy.id()));
}

#[test]
fn reads_filters_like_the_original() {
    let table = table_of_golden("query");
    for (filters, output) in golden::cases(include_str!("../../../../../tools/compare/golden/rbms/ai-record-filters.json")) {
        let filters: Vec<Filter> = serde_json::from_value(filters).unwrap();
        let search = Search {
            filters,
            sort_field: SortField::Bp,
            sort_dir: SortDirection::Asc,
            limit: 5,
        };
        let compiled = match compile_search(&search, &table) {
            Ok(Compiled { conditions, entries }) => {
                let charts = entries.map(|entries| entries.into_iter().map(|place| &table.entries[place].title).collect::<Vec<_>>());
                json!({ "conditions": conditions, "charts": charts })
            }
            Err(issues) => json!({ "issues": issues }),
        };
        assert_eq!(compiled, output, "{:?}", search.filters);
    }
}

#[test]
fn describes_the_filters_like_the_original() {
    let table = table_of_golden("query");
    // The moment at which the original was asked.
    let now = Timestamp::from_millis(1_793_804_400_000).unwrap();
    for (question, output) in golden::cases(include_str!("../../../../../tools/compare/golden/rbms/ai-record-question.json")) {
        let question = plain_question(question.as_str().unwrap());
        assert_eq!(subject_key(&question), output["subject"], "{question}");
        assert_eq!(json::to_string(&digest(&question, &table, now)), output["digest"], "{question}");
    }
}

#[tokio::test]
async fn arranges_the_charts_of_the_table_like_the_original() {
    let table = table_of_golden("query");
    for (input, output) in golden::cases(include_str!("../../../../../tools/compare/golden/rbms/ai-record-answer.json")) {
        let mut search: Search = serde_json::from_value(input.clone()).unwrap();
        search.limit = search.limit.clamp(1, MAX_ROWS);
        let bests: Vec<RecordRow> = serde_json::from_value(input["bests"].clone()).unwrap();
        let played = input["played"].as_array().unwrap().iter();
        let played: HashSet<String> = played.map(|md5| md5.as_str().unwrap().repeat(32)).collect();
        let found = compile_search(&search, &table).map(|Compiled { conditions, entries }| Found {
            source: ResultSource::Table,
            rows: arrange(
                &table,
                &entries.unwrap(),
                bests,
                accepts_unplayed(&conditions).then_some(&played),
                (search.sort_field, search.sort_dir),
                usize::try_from(search.limit).unwrap(),
            ),
        });
        let answer = Answer::of(search, None, found, None);
        assert_eq!(json::to_string(&json!(answer)), output, "{input}");
    }
    let unread = read(crate::rbms::extract::parse::<Search>(b"{}").err().unwrap()).await;
    assert_eq!(unread.body["error"]["details"]["field"], Value::from("filters"));
}
