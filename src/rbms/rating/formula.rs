//! What results are worth. All numbers have two decimals and are rounded as often as in the original, because every rounding counts.

use std::{cmp::Ordering, collections::HashMap};

use serde::Serialize;

use crate::{
    javascript::number,
    rbms::{number::serialize_plain, table::Table},
};

/// How many of the best charts of a player count.
pub const RATING_CHARTS: usize = 30;
const MAX_CANDIDATES: usize = 30;
/// The names of the lamps by their number.
const LAMPS: [&str; 11] = [
    "NoPlay",
    "Failed",
    "AssistEasy",
    "LightAssistEasy",
    "Easy",
    "Normal",
    "Hard",
    "ExHard",
    "FullCombo",
    "Perfect",
    "Max",
];
const LIGHT_ASSIST_EASY: usize = 3;
const EASY: usize = 4;
/// The lowest lamp that somebody gets for clearing a chart.
const FIRST_CLEAR: i8 = 2;
const LAMP_POINTS: [f64; 11] = [0.0, 0.0, -1.0, -1.0, 0.0, 0.5, 1.0, 2.0, 3.0, 3.0, 3.0];
/// A clear with an automatic turntable counts like the lamp of its gauge, and then this much less.
const SCRATCH_AUTO_POINTS: f64 = -1.0;
/// A result is measured in twenty-sevenths of the highest one.
const RATE_STEPS: f64 = 27.0;
/// What results are worth. Between these the points go up in a straight line.
const ANCHORS: [Anchor; 6] = [
    Anchor::new(None, 12.0, -3.0),
    Anchor::new(None, 15.0, -2.0),
    Anchor::new(Some("A"), 18.0, -1.0),
    Anchor::new(Some("AA"), 21.0, 0.0),
    Anchor::new(Some("AAA"), 24.0, 2.0),
    Anchor::new(None, 27.0, 4.0),
];
/// Where the grade A begins, which is expected of a first clear.
const FIRST_CLEAR_STEP: f64 = 18.0;
/// The lamps that are offered as the next step, with the share of notes that may be missed at most for them to be in reach.
const LAMP_STEPS: [(usize, f64); 4] = [(EASY, f64::INFINITY), (6, 0.06), (7, 0.02), (8, 0.005)];
/// How much of the highest result may be missing at most for the next grade to be in reach.
const MAX_MISSING_RATE: f64 = 0.05;
/// How far a chart may be from the level that the player plays at to be offered.
const CANDIDATE_RANGE: f64 = 1.5;

/// The levels of the other two tables on the scale of the first one, from 0 on.
const SATELLITE_LEVELS: [f64; 13] = [0.0, 1.5, 3.0, 5.0, 6.5, 8.5, 10.5, 12.0, 13.5, 15.5, 16.5, 17.5, 19.0];
const STELLA_LEVELS: [f64; 13] = [20.0, 21.0, 22.0, 23.0, 23.5, 24.0, 24.5, 25.0, 25.5, 26.0, 26.5, 27.0, 28.0];
const INSANE_LEVELS: u8 = 25;

struct Anchor {
    /// The grade that begins here, if it is offered as a next step.
    rank: Option<&'static str>,
    step: f64,
    points: f64,
}

/// The charts that count, by their MD5.
pub type Charts = HashMap<String, Chart>;

/// A chart of a table that counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub title: String,
    pub artist: String,
    /// The level as the table writes it.
    pub label: String,
    /// What the level is worth.
    pub value: f64,
}

/// The best lamp and the most points of a player on a chart, which can come from different plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Best {
    pub md5: String,
    pub clear: i8,
    pub assist_grade: i8,
    pub ex_score: i32,
    pub total_notes: i32,
    pub minbp: i32,
    pub scratch_auto: bool,
    pub updated_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Points {
    #[serde(serialize_with = "serialize_plain")]
    pub level: f64,
    #[serde(serialize_with = "serialize_plain")]
    pub score: f64,
    #[serde(serialize_with = "serialize_plain")]
    pub lamp: f64,
    #[serde(serialize_with = "serialize_plain")]
    pub total: f64,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub md5: String,
    pub chart: Chart,
    pub best: Best,
    pub points: Points,
}

#[derive(Debug)]
pub struct Rating {
    pub total: f64,
    pub average: f64,
    /// How many charts could count.
    pub rated_charts: usize,
    /// The charts that do count, from the best one on.
    pub entries: Vec<Entry>,
}

/// What a player could do next on a chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Step {
    Lamp { lamp: &'static str },
    Rank { rank: &'static str },
}

#[derive(Debug)]
pub struct Candidate {
    pub md5: String,
    pub chart: Chart,
    pub best: Option<Best>,
    pub step: Step,
    /// How much the total goes up.
    pub gain: f64,
}

impl Anchor {
    const fn new(rank: Option<&'static str>, step: f64, points: f64) -> Self {
        Self { rank, step, points }
    }
}

impl Best {
    fn step(&self) -> f64 {
        if self.total_notes > 0 {
            f64::from(self.ex_score) * RATE_STEPS / (f64::from(self.total_notes) * 2.0)
        } else {
            0.0
        }
    }

    /// The lamp that counts.
    fn lamp(&self) -> usize {
        let lamp = lamp_index(self.clear);
        if self.scratch_auto && lamp == LIGHT_ASSIST_EASY {
            LIGHT_ASSIST_EASY + usize::try_from(self.assist_grade).unwrap_or_default()
        } else {
            lamp
        }
    }

    fn is_clear(&self) -> bool {
        self.clear >= FIRST_CLEAR
    }

    /// What this is worth on a chart, or nothing without a clear.
    pub fn points(&self, value: f64) -> Option<Points> {
        self.is_clear().then(|| points(value, self.step(), self.lamp(), self.scratch_auto))
    }
}

pub fn lamp_name(clear: i8) -> &'static str {
    LAMPS[lamp_index(clear)]
}

fn lamp_index(clear: i8) -> usize {
    usize::try_from(clear).ok().filter(|lamp| *lamp < LAMPS.len()).unwrap_or_default()
}

fn round(value: f64) -> f64 {
    number::round(value * 100.0) / 100.0
}

/// What a level is worth, or nothing if the table or the level does not count.
fn value_of(table: &str, level: &str) -> Option<f64> {
    let number = level.parse::<u8>().ok().filter(|number| number.to_string() == level)?;
    match table {
        "insane1" => (1..=INSANE_LEVELS).contains(&number).then(|| f64::from(number)),
        "stella-sl" => SATELLITE_LEVELS.get(usize::from(number)).copied(),
        "stella-st" => STELLA_LEVELS.get(usize::from(number)).copied(),
        _ => None,
    }
}

/// Lists every chart of the tables that count once, with the highest value that it has in one of them.
pub fn index<'a>(tables: impl IntoIterator<Item = &'a Table>) -> Charts {
    let mut charts = Charts::new();
    for table in tables {
        for entry in &table.entries {
            let Some(value) = value_of(&table.id, &entry.level) else {
                continue;
            };
            if charts.get(&entry.md5).is_some_and(|known| known.value >= value) {
                continue;
            }
            let chart = Chart {
                title: entry.title.clone(),
                artist: entry.artist.clone(),
                label: format!("{}{}", table.symbol, entry.level),
                value,
            };
            charts.insert(entry.md5.clone(), chart);
        }
    }
    charts
}

fn score_points(step: f64) -> f64 {
    let (first, last) = (&ANCHORS[0], &ANCHORS[ANCHORS.len() - 1]);
    if step < first.step {
        return first.points;
    }
    let between = ANCHORS.windows(2).find(|anchors| step < anchors[1].step);
    between.map_or(last.points, |anchors| {
        let (low, high) = (&anchors[0], &anchors[1]);
        low.points + ((step - low.step) / (high.step - low.step)) * (high.points - low.points)
    })
}

fn points(value: f64, step: f64, lamp: usize, scratch_auto: bool) -> Points {
    let score = round(score_points(step));
    let lamp = LAMP_POINTS.get(lamp).copied().unwrap_or_default() + if scratch_auto { SCRATCH_AUTO_POINTS } else { 0.0 };
    Points {
        level: value,
        score,
        lamp,
        total: round(value + score + lamp).max(0.0),
    }
}

/// Chooses between the results of a player on a chart, with and without an automatic turntable. The one that is worth more counts, and
/// the one without if both are the same.
pub fn pick<'a>(charts: &Charts, bests: &'a [Best]) -> Vec<&'a Best> {
    let mut picked: HashMap<&str, (&Best, f64)> = HashMap::new();
    for best in bests {
        let Some(chart) = charts.get(&best.md5) else {
            continue;
        };
        let total = best.points(chart.value).map_or(-1.0, |points| points.total);
        let known = picked.get(best.md5.as_str());
        let is_better = known.is_none_or(|(known, known_total)| match known_total.total_cmp(&total) {
            Ordering::Greater => false,
            Ordering::Equal => known.scratch_auto,
            Ordering::Less => true,
        });
        if is_better {
            picked.insert(&best.md5, (best, total));
        }
    }
    picked.into_values().map(|(best, _)| best).collect()
}

/// Adds up the best charts of a player.
pub fn rate<'a>(charts: &Charts, bests: impl IntoIterator<Item = &'a Best>) -> Rating {
    let rated = bests.into_iter().filter_map(|best| {
        let chart = charts.get(&best.md5)?;
        Some((best, chart, best.points(chart.value)?))
    });
    let mut rated: Vec<_> = rated.collect();
    rated.sort_by(|(left, _, left_points), (right, _, right_points)| {
        let by_points = right_points.total.total_cmp(&left_points.total);
        by_points.then_with(|| left.md5.cmp(&right.md5))
    });
    let entries: Vec<_> = rated
        .iter()
        .take(RATING_CHARTS)
        .map(|(best, chart, points)| Entry {
            md5: best.md5.clone(),
            chart: (*chart).clone(),
            best: (*best).clone(),
            points: *points,
        })
        .collect();
    let total = round(entries.iter().fold(0.0, |sum, entry| sum + entry.points.total));
    Rating {
        total,
        average: if entries.is_empty() {
            0.0
        } else {
            round(total / count(entries.len()))
        },
        rated_charts: rated.len(),
        entries,
    }
}

/// Finds the charts on which one step raises the total most, near the level of those that count.
pub fn candidates(charts: &Charts, bests: &[&Best], rating: &Rating) -> Vec<Candidate> {
    let Some(last) = rating.entries.last() else {
        return Vec::new();
    };
    let bests: HashMap<&str, &Best> = bests.iter().map(|best| (best.md5.as_str(), *best)).collect();
    let counted = rating.entries.iter().map(|entry| (entry.md5.as_str(), entry.points.total));
    let counted: HashMap<&str, f64> = counted.collect();
    // What a chart that does not count yet has to beat.
    let floor = if rating.entries.len() < RATING_CHARTS {
        0.0
    } else {
        last.points.total
    };
    let level = rating.entries.iter().fold(0.0, |sum, entry| sum + entry.chart.value) / count(rating.entries.len());
    let automatic = rating.entries.iter().filter(|entry| entry.best.scratch_auto).count();
    let is_automatic_player = automatic * 2 > rating.entries.len();

    let candidate = |(md5, chart): (&String, &Chart)| {
        if (chart.value - level).abs() > CANDIDATE_RANGE {
            return None;
        }
        let best = bests.get(md5.as_str()).copied();
        let steps = match best.filter(|best| best.is_clear()) {
            Some(best) => [lamp_step(chart.value, best), rank_step(chart.value, best)],
            None => [Some(first_clear(chart.value, best, is_automatic_player)), None],
        };
        let base = counted.get(md5.as_str()).copied().unwrap_or(floor);
        let gains = steps.into_iter().flatten().map(|(step, total)| (step, round(total - base)));
        let mut best_step: Option<(Step, f64)> = None;
        for (step, gain) in gains.filter(|(_, gain)| *gain > 0.0) {
            if best_step.is_none_or(|(_, known)| gain > known) {
                best_step = Some((step, gain));
            }
        }
        let (step, gain) = best_step?;
        Some(Candidate {
            md5: md5.clone(),
            chart: chart.clone(),
            best: best.cloned(),
            step,
            gain,
        })
    };
    let mut candidates: Vec<_> = charts.iter().filter_map(candidate).collect();
    candidates.sort_by(|left, right| {
        let distance = |candidate: &Candidate| (candidate.chart.value - level).abs();
        let by_gain = right.gain.total_cmp(&left.gain);
        by_gain
            .then_with(|| distance(left).total_cmp(&distance(right)))
            .then_with(|| left.md5.cmp(&right.md5))
    });
    candidates.truncate(MAX_CANDIDATES);
    candidates
}

fn lamp_step(value: f64, best: &Best) -> Option<(Step, f64)> {
    let lamp = best.lamp();
    let (next, max_missed) = LAMP_STEPS.into_iter().find(|(next, _)| *next > lamp)?;
    if f64::from(best.minbp) > f64::from(best.total_notes) * max_missed {
        return None;
    }
    let total = points(value, best.step(), next, best.scratch_auto).total;
    Some((Step::Lamp { lamp: LAMPS[next] }, total))
}

fn rank_step(value: f64, best: &Best) -> Option<(Step, f64)> {
    let current = best.step();
    let next = ANCHORS.iter().find(|anchor| anchor.step > current)?;
    let rank = next.rank?;
    if (next.step - current) / RATE_STEPS > MAX_MISSING_RATE {
        return None;
    }
    let total = points(value, next.step, best.lamp(), best.scratch_auto).total;
    Some((Step::Rank { rank }, total))
}

/// Expects the grade A of a first clear, or the one that the player has reached already.
fn first_clear(value: f64, best: Option<&Best>, is_automatic_player: bool) -> (Step, f64) {
    let step = best.map_or(0.0, Best::step).max(FIRST_CLEAR_STEP);
    let scratch_auto = best.map_or(is_automatic_player, |best| best.scratch_auto);
    let total = points(value, step, EASY, scratch_auto).total;
    (Step::Lamp { lamp: LAMPS[EASY] }, total)
}

fn count(entries: usize) -> f64 {
    u32::try_from(entries).map_or(f64::MAX, f64::from)
}
