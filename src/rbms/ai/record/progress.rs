//! The charts of the difficulty table as the features pick from them: how far the player is on each, and what it is made of.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::{PERCENT, PERCENT_DECIMALS, compare_texts};
use crate::rbms::{
    Rbms,
    ai::table_progress::{LevelProgress, LevelSummary},
    analysis::{
        chart_features::{ChartFeatureExtras, read_chart_feature_extras},
        constants::RATIO_DECIMALS,
        number::{ascending, float, round_to_decimals},
        record::Record,
        weakness_key::{DensityPart, WeaknessKey},
    },
    error::Result,
    score::play::Lamp,
    table::{Table, TableEntry, TableRecords},
    trace::StoredFeatures,
};

/// Charts to challenge come from so many levels on either side of the frontier.
const CHALLENGE_LEVELS: usize = 1;
/// A folder for practice also has charts from further below.
const PRACTICE_LEVELS_BELOW: usize = 2;
/// A chart loses this when it is not at the frontier itself.
const LEVEL_DISTANCE: f64 = 1.5;
const SCORE_DECIMALS: i32 = 3;

const MAX_TAGS: usize = 3;
/// From this share of the notes on, a chart has a tag.
pub const MIN_TAG_RATIO: f64 = 0.05;
/// These say little about a chart on their own.
const HIDDEN_TAGS: [&str; 2] = ["ln_end", "with_scratch"];

/// From this share on, a chart trains a weakness.
pub const MIN_WEAKNESS_SHARE: f64 = 0.1;
/// A chart trains the density limit when it is between these multiples of the limit.
const DENSITY_BAND: [f64; 2] = [0.9, 1.15];
/// A chart is too dense beyond this multiple of the limit.
pub const DENSITY_OVER_RATIO: f64 = 1.25;
const EX_PER_NOTE: i64 = 2;
const MILLIS_PER_SECOND: f64 = 1000.0;

/// A chart with the best result of the player.
#[derive(Clone, Copy, Debug)]
pub struct ChartProgress<'a> {
    pub entry: &'a TableEntry,
    pub level_index: usize,
    pub lamp: Lamp,
    pub assist_grade: i8,
    pub ex_rate: Option<f64>,
    pub bp: Option<i32>,
    pub played_at: Option<i64>,
}

/// Every chart of the table once, in its order, and the levels that have charts.
#[derive(Debug)]
pub struct TableProgress<'a> {
    pub table: &'a Table,
    pub charts: Vec<ChartProgress<'a>>,
    pub summary: LevelSummary,
}

/// Why a chart is worth a challenge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChallengeKind {
    Failed,
    Unplayed,
    LampUp,
}

pub struct Challenge<'a> {
    pub chart: ChartProgress<'a>,
    pub kind: ChallengeKind,
    pub score: f64,
}

#[derive(Clone, Debug, Serialize)]
struct TagShare {
    tag: String,
    ratio: f64,
}

/// A chart as the AI and the pages are told of it.
#[derive(Clone, Debug, Serialize)]
pub struct Candidate {
    key: String,
    pub md5: String,
    pub title: String,
    pub artist: String,
    level: String,
    lamp: Lamp,
    assist_grade: i8,
    ex_rate: Option<f64>,
    bp: Option<i32>,
    tags: Vec<TagShare>,
    /// Only charts that are picked as the next challenges have one.
    #[serde(flatten)]
    pub ranking: Option<Ranking>,
}

/// Why a chart is among the next challenges.
#[derive(Clone, Debug, Serialize)]
pub struct Ranking {
    pub kind: ChallengeKind,
    pub score: f64,
    /// The weaknesses that the chart trains.
    pub focus_keys: Vec<String>,
}

/// What a chart is made of, for those that somebody has uploaded the layout of.
#[derive(Clone, Debug)]
pub struct Features {
    pub shares: Record<String, f64>,
    pub is_stale: bool,
    /// Missing when an older version of the analysis looked at the chart.
    pub extras: Option<Extras>,
}

#[derive(Clone, Debug)]
pub struct Extras {
    pub chart: ChartFeatureExtras,
    soflan_events: f64,
    length_ms: f64,
}

/// By the MD5 of the chart.
pub type FeaturesOfCharts = HashMap<String, Features>;

impl ChartProgress<'_> {
    fn challenge_kind(&self) -> Option<ChallengeKind> {
        match self.lamp {
            Lamp::NoPlay => Some(ChallengeKind::Unplayed),
            Lamp::Failed => Some(ChallengeKind::Failed),
            lamp if lamp < Lamp::Hard => Some(ChallengeKind::LampUp),
            _ => None,
        }
    }
}

impl ChallengeKind {
    /// A chart that was almost cleared counts more than one that nobody knows, and that more than a better lamp.
    const fn weight(self) -> f64 {
        match self {
            Self::Failed => 3.0,
            Self::Unplayed => 2.0,
            Self::LampUp => 1.0,
        }
    }
}

/// The share of the points that a chart has, in percent.
fn ex_rate_of(ex_score: i32, notes: i32) -> Option<f64> {
    let max = float(EX_PER_NOTE * i64::from(notes));
    (notes > 0).then(|| round_to_decimals(f64::from(ex_score) / max * PERCENT, PERCENT_DECIMALS))
}

impl<'a> TableProgress<'a> {
    pub fn of(table: &'a Table, records: &TableRecords) -> Self {
        let level_indexes: HashMap<&str, usize> = table.levels.iter().map(String::as_str).zip(0..).collect();
        let mut seen = HashSet::new();
        let entries = table.entries.iter().filter(|entry| seen.insert(entry.md5.as_str()));
        let charts = entries.map(|entry| {
            let record = records.records.get(&entry.md5);
            ChartProgress {
                entry,
                level_index: level_indexes.get(entry.level.as_str()).copied().unwrap_or(table.levels.len()),
                lamp: record.and_then(|record| record.clear.parse().ok()).unwrap_or(Lamp::NoPlay),
                assist_grade: record.map_or(0, |record| record.assist_grade),
                ex_rate: record.and_then(|record| ex_rate_of(record.ex_score, record.total_notes)),
                bp: record.map(|record| record.minbp),
                played_at: record.map(|record| record.played_at),
            }
        });
        Self {
            table,
            charts: charts.collect(),
            summary: LevelSummary::of(table, records),
        }
    }

    pub fn frontier(&self) -> Option<&LevelProgress> {
        self.summary.levels.get(self.summary.frontier?)
    }

    pub fn is_played(&self) -> bool {
        self.charts.iter().any(|chart| chart.lamp > Lamp::NoPlay)
    }

    /// The levels up to so many below and above the frontier.
    pub fn levels_around(&self, frontier: usize, below: usize, above: usize) -> &[LevelProgress] {
        let levels = &self.summary.levels;
        let end = (frontier + above + 1).min(levels.len());
        &levels[frontier.saturating_sub(below).min(end)..end]
    }

    fn charts_around(&self, frontier: usize, below: usize, above: usize) -> Vec<ChartProgress<'a>> {
        let levels = self.levels_around(frontier, below, above);
        let is_near = |chart: &&ChartProgress<'_>| levels.iter().any(|level| level.level == chart.entry.level);
        self.charts.iter().filter(is_near).copied().collect()
    }

    /// The charts that can be a challenge.
    pub fn challenge_window(&self) -> Vec<ChartProgress<'a>> {
        let frontier = self.summary.frontier;
        frontier.map_or_else(Vec::new, |frontier| {
            self.charts_around(frontier, CHALLENGE_LEVELS, CHALLENGE_LEVELS)
        })
    }

    /// The charts to practise with, up to a full combo.
    pub fn practice_pool(&self) -> Vec<ChartProgress<'a>> {
        let mut pool = self.charts_around(self.summary.frontier.unwrap_or_default(), PRACTICE_LEVELS_BELOW, CHALLENGE_LEVELS);
        pool.retain(|chart| chart.lamp < Lamp::FullCombo);
        pool
    }

    /// The best charts to challenge next. Equally good ones are in the order of the table.
    pub fn challenges(&self, limit: usize, bonus_of: impl Fn(&ChartProgress<'_>) -> f64) -> Vec<Challenge<'a>> {
        let Some(frontier) = self.frontier() else {
            return Vec::new();
        };
        let challenges = self.challenge_window().into_iter().filter_map(|chart| {
            let kind = chart.challenge_kind()?;
            let distance = if chart.entry.level == frontier.level { 0.0 } else { LEVEL_DISTANCE };
            let closeness = match (kind, chart.ex_rate) {
                (ChallengeKind::Failed, Some(ex_rate)) => ex_rate / PERCENT,
                _ => 0.0,
            };
            let score = kind.weight() - distance + closeness + bonus_of(&chart);
            Some(Challenge {
                chart,
                kind,
                score: round_to_decimals(score, SCORE_DECIMALS),
            })
        });
        let mut challenges: Vec<_> = challenges.collect();
        challenges.sort_by(|left, right| {
            let by_table = || {
                let (left, right) = (&left.chart, &right.chart);
                left.level_index
                    .cmp(&right.level_index)
                    .then_with(|| compare_texts(&left.entry.title, &right.entry.title))
                    .then_with(|| compare_texts(&left.entry.md5, &right.entry.md5))
            };
            ascending(&right.score, &left.score).then_with(by_table)
        });
        challenges.truncate(limit);
        challenges
    }
}

impl Candidate {
    pub fn of(chart: &ChartProgress<'_>, features: &FeaturesOfCharts) -> Self {
        let TableEntry {
            md5, title, artist, level, ..
        } = chart.entry;
        Self {
            key: format!("chart.{md5}"),
            md5: md5.clone(),
            title: title.clone(),
            artist: artist.clone(),
            level: level.clone(),
            lamp: chart.lamp,
            assist_grade: chart.assist_grade,
            ex_rate: chart.ex_rate,
            bp: chart.bp,
            tags: features.get(md5).map_or_default(|features| top_tags(&features.shares)),
            ranking: None,
        }
    }
}

/// The tags that most notes of a chart have.
fn top_tags(shares: &Record<String, f64>) -> Vec<TagShare> {
    let shown = shares
        .iter()
        .filter(|(tag, ratio)| !HIDDEN_TAGS.contains(&tag.as_str()) && **ratio >= MIN_TAG_RATIO);
    let mut tags: Vec<_> = shown
        .map(|(tag, ratio)| TagShare {
            tag: tag.clone(),
            ratio: *ratio,
        })
        .collect();
    tags.sort_by(|left, right| ascending(&right.ratio, &left.ratio).then_with(|| compare_texts(&left.tag, &right.tag)));
    tags.truncate(MAX_TAGS);
    tags
}

impl From<StoredFeatures> for Features {
    fn from(stored: StoredFeatures) -> Self {
        let number = |place: &str| {
            stored
                .features
                .pointer(place)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or_default()
        };
        let extras = || {
            Some(Extras {
                chart: read_chart_feature_extras(&stored.features)?,
                soflan_events: number("/soflan/tempo_jumps") + number("/soflan/long_stops"),
                length_ms: number("/length_ms"),
            })
        };
        Self {
            shares: stored.tag_shares(),
            is_stale: stored.is_stale,
            extras: if stored.is_stale { None } else { extras() },
        }
    }
}

impl Features {
    /// How much of a chart trains a weakness, from nothing to one. What the options of a player change picks no charts.
    fn share_of(&self, key: WeaknessKey, limit_nps: Option<f64>) -> f64 {
        if let WeaknessKey::Tag(tag) | WeaknessKey::Solo(tag) = key {
            return self.shares.get(<&str>::from(tag)).copied().unwrap_or_default();
        }
        let Some(extras) = &self.extras else {
            return 0.0;
        };
        let nps = &extras.chart.nps;
        let is_trained = match key {
            WeaknessKey::Combo(combo) => return extras.chart.combos.get(combo.to_string().as_str()).copied().unwrap_or_default(),
            WeaknessKey::Density(DensityPart::Sustained) if extras.length_ms > 0.0 => {
                return round_to_decimals((nps.sustained_s * MILLIS_PER_SECOND / extras.length_ms).min(1.0), RATIO_DECIMALS);
            }
            WeaknessKey::Bpm(band) => extras.chart.bpm_main_band == band,
            WeaknessKey::Soflan(_) => extras.soflan_events > 0.0,
            WeaknessKey::Density(DensityPart::Limit) => limit_nps.is_some_and(|limit| {
                let [low, high] = DENSITY_BAND;
                nps.p90_2s >= limit * low && nps.p90_2s <= limit * high
            }),
            _ => false,
        };
        if is_trained { 1.0 } else { 0.0 }
    }

    /// Whether a chart is far denser than what the player keeps up with.
    pub fn is_too_dense(&self, limit_nps: Option<f64>) -> bool {
        let extras = self.extras.as_ref();
        extras
            .zip(limit_nps)
            .is_some_and(|(extras, limit)| extras.chart.nps.p90_2s > limit * DENSITY_OVER_RATIO)
    }
}

/// How much of a chart trains a weakness. Nothing is known of one without a layout.
pub fn weakness_share(features: Option<&Features>, key: WeaknessKey, limit_nps: Option<f64>) -> f64 {
    features.map_or(0.0, |features| features.share_of(key, limit_nps))
}

/// The charts that train a weakness most.
pub fn charts_for_weakness<'a>(
    pool: &[ChartProgress<'a>],
    key: WeaknessKey,
    features: &FeaturesOfCharts,
    limit_nps: Option<f64>,
) -> Vec<ChartProgress<'a>> {
    let shares = pool
        .iter()
        .map(|chart| (chart, weakness_share(features.get(&chart.entry.md5), key, limit_nps)));
    let mut shares: Vec<_> = shares.filter(|(_, share)| *share >= MIN_WEAKNESS_SHARE).collect();
    shares.sort_by(|(left, left_share), (right, right_share)| {
        ascending(right_share, left_share)
            .then_with(|| left.level_index.cmp(&right.level_index))
            .then_with(|| compare_texts(&left.entry.md5, &right.entry.md5))
    });
    shares.into_iter().map(|(chart, _)| *chart).collect()
}

impl Rbms {
    pub(super) async fn chart_progress<'a>(&self, table: &'a Table, account_id: &str) -> Result<TableProgress<'a>> {
        Ok(TableProgress::of(table, &self.table_records(table, account_id).await?))
    }

    pub(super) async fn features_of(&self, charts: &[ChartProgress<'_>]) -> Result<FeaturesOfCharts> {
        let md5s: Vec<&str> = charts.iter().map(|chart| chart.entry.md5.as_str()).collect();
        let features = self.chart_features(&md5s).await?;
        Ok(features.into_iter().map(|(md5, features)| (md5, features.into())).collect())
    }
}
