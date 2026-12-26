use std::collections::{HashMap, HashSet, hash_map::Entry};

use serde::Serialize;

use super::input::{Difficulty, ImportedChart};
use crate::iidx::chart_title::match_key;

/// The table only has charts of this level. Ids are made from titles alone, so another level would be taken for the same chart.
const LEVEL: u8 = 12;
const MAX_UNMATCHED: usize = 200;

/// A chart that the table has now.
pub struct KnownChart {
    pub id: String,
    pub title: String,
    pub difficulty: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Unmatched {
    title: String,
    difficulty: Difficulty,
}

/// Which charts of the table the ones of an import are.
pub struct Matches {
    /// All that were sent, of any level.
    pub received_count: usize,
    /// The last result of each chart under the id that it has in the table, in the order in which the charts first came.
    pub matched: Vec<(String, ImportedChart)>,
    pub unmatched: Vec<Unmatched>,
}

/// Keeps the place of what came first and the value of what came last, like a `Map` of JavaScript.
#[derive(Default)]
struct LastValues {
    places: HashMap<String, usize>,
    values: Vec<(String, ImportedChart)>,
}

impl LastValues {
    fn set(&mut self, id: String, chart: ImportedChart) {
        match self.places.entry(id) {
            Entry::Occupied(place) => self.values[*place.get()].1 = chart,
            Entry::Vacant(place) => {
                self.values.push((place.key().clone(), chart));
                place.insert(self.values.len() - 1);
            }
        }
    }
}

/// Finds charts by what their titles have in common. Two that cannot be told apart are left out, because a wrong match is worse than
/// none.
fn index(known: &[KnownChart]) -> HashMap<String, Option<&str>> {
    let mut index = HashMap::new();
    for chart in known {
        index
            .entry(match_key(&chart.title, &chart.difficulty))
            .and_modify(|id| *id = None)
            .or_insert(Some(chart.id.as_str()));
    }
    index
}

impl Matches {
    pub fn find(known: &[KnownChart], charts: Vec<ImportedChart>) -> Self {
        let ids: HashSet<_> = known.iter().map(|chart| chart.id.as_str()).collect();
        let index = index(known);
        let received_count = charts.len();
        let (mut matched, mut unmatched) = (LastValues::default(), LastValues::default());
        for chart in charts.into_iter().filter(|chart| chart.level == LEVEL) {
            if ids.contains(chart.chart_id.as_str()) {
                matched.set(chart.chart_id.clone(), chart);
                continue;
            }
            match index.get(&match_key(&chart.title, chart.difficulty.into())).copied().flatten() {
                Some(id) => matched.set(id.to_owned(), chart),
                None => unmatched.set(chart.chart_id.clone(), chart),
            }
        }
        let unmatched = unmatched.values.into_iter().take(MAX_UNMATCHED).map(|(_, chart)| Unmatched {
            title: chart.title,
            difficulty: chart.difficulty,
        });
        Self {
            received_count,
            matched: matched.values,
            unmatched: unmatched.collect(),
        }
    }
}
