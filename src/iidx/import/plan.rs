use std::collections::HashMap;

use super::input::ImportedChart;
use crate::{
    iidx::record::{Lamp, ScoreGrade},
    time::Timestamp,
};

/// What is recorded about a chart before an import.
pub struct Current {
    pub chart_id: String,
    pub lamp: Lamp,
    pub score_grade: Option<ScoreGrade>,
    pub ex_score: Option<i64>,
    pub miss_count: Option<i64>,
    pub updated_at: Timestamp,
}

/// What an import makes of a record.
#[derive(Debug)]
pub struct Change {
    pub chart_id: String,
    /// Nothing if there was no record.
    pub previous_lamp: Option<Lamp>,
    pub lamp: Lamp,
    pub score_grade: Option<ScoreGrade>,
    pub ex_score: Option<i64>,
    pub miss_count: Option<i64>,
}

/// Decides which records an import changes. What was recorded after it was observed stays, and so does what it does not know.
pub fn plan(current: Vec<Current>, matched: &[(String, ImportedChart)], observed_at: Timestamp) -> Vec<Change> {
    let current: HashMap<_, _> = current.into_iter().map(|record| (record.chart_id.clone(), record)).collect();
    let change = |(chart_id, chart): &(String, ImportedChart)| {
        // The site of the game lists every chart. Those without a result say nothing.
        if chart.lamp == Lamp::NoPlay {
            return None;
        }
        let current = current.get(chart_id);
        if current.is_some_and(|current| current.updated_at > observed_at) {
            return None;
        }
        let change = Change {
            chart_id: chart_id.clone(),
            previous_lamp: current.map(|current| current.lamp),
            lamp: chart.lamp,
            score_grade: chart.score_grade.or(current.and_then(|current| current.score_grade)),
            ex_score: chart.ex_score.or(current.and_then(|current| current.ex_score)),
            miss_count: chart.miss_count.or(current.and_then(|current| current.miss_count)),
        };
        let is_same = current.is_some_and(|current| {
            current.lamp == change.lamp
                && current.score_grade == change.score_grade
                && current.ex_score == change.ex_score
                && current.miss_count == change.miss_count
        });
        (!is_same).then_some(change)
    };
    matched.iter().filter_map(change).collect()
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::{Value, json};

    use super::*;
    use crate::{
        golden,
        iidx::import::{
            matching::{KnownChart, Matches},
            show,
        },
    };

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Case {
        name: String,
        current: Vec<Stored>,
        catalog: Vec<Known>,
        charts: Vec<ImportedChart>,
        observed_at: Timestamp,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Stored {
        chart_id: String,
        lamp: Lamp,
        score_grade: Option<ScoreGrade>,
        ex_score: Option<i64>,
        miss_count: Option<i64>,
        updated_at: Timestamp,
    }

    #[derive(Deserialize)]
    struct Known {
        id: String,
        title: String,
        difficulty: String,
    }

    fn describe(change: &Change) -> Value {
        json!({
            "chartId": change.chart_id,
            "lamp": change.lamp,
            "scoreGrade": change.score_grade,
            "exScore": change.ex_score,
            "missCount": change.miss_count,
            "previousLamp": change.previous_lamp,
        })
    }

    #[test]
    fn tells_about_the_first_changes_only() {
        let change = || Change {
            chart_id: String::new(),
            previous_lamp: None,
            lamp: Lamp::Hard,
            score_grade: None,
            ex_score: None,
            miss_count: None,
        };
        let changes: Vec<_> = std::iter::repeat_with(change).take(1001).collect();
        assert_eq!(show(&changes).len(), 1000);
    }

    #[test]
    fn merges_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/iidx/import-plan.json")) {
            let case: Case = serde_json::from_value(input).unwrap();
            let current = case.current.into_iter().map(|record| Current {
                chart_id: record.chart_id,
                lamp: record.lamp,
                score_grade: record.score_grade,
                ex_score: record.ex_score,
                miss_count: record.miss_count,
                updated_at: record.updated_at,
            });
            let known = case.catalog.into_iter().map(|chart| KnownChart {
                id: chart.id,
                title: chart.title,
                difficulty: chart.difficulty,
            });
            let matches = Matches::find(&known.collect::<Vec<_>>(), case.charts);
            let changes = plan(current.collect(), &matches.matched, case.observed_at);
            let result = json!({
                "receivedCount": matches.received_count,
                "matchedCount": matches.matched.len(),
                "changedCount": changes.len(),
                "changes": changes.iter().map(describe).collect::<Vec<_>>(),
                "unmatched": matches.unmatched,
                "shown": show(&changes),
            });
            assert_eq!(result, output, "{}", case.name);
        }
    }
}
