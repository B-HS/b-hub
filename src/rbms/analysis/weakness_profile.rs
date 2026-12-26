use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use strum::VariantArray;

use super::{
    constants::{BpmBand, Hand, LANE_NAMES, MICROS_PER_MILLI, NPS_BIN_TOP, NPS_SUMMARY_DECIMALS, PEAK_NPS_DECIMALS},
    number::{ascending, count, float, is_same, round_ratio, round_to_decimals, sum},
    pattern_tags::PatternTag,
    play_cells::{CompactCell, EX_PER_PGREAT, TimingMoments},
    play_metrics::{PlayMetrics, Tally},
    profile_stats::{
        Cluster, ClusterTest, Correction, CurvePoint, Monotone, benjamini_hochberg, cluster_robust_test, first_crossing,
        isotonic_regression,
    },
    record::Record,
    sample::{Evidence, Leaning},
    tag_combos::{COMBO_TAGS, Combo},
    trace_analysis::TraceSummary,
    training_kinds::{TrainingKind, training_kinds},
    weakness_key::{DensityPart, SoflanPart, WeaknessKey, WeaknessKind},
};

/// The generation of the profile. Stored profiles of a lower one are worked out again.
pub const PROFILE_VERSION: i64 = 3;
/// Fewer plays than this give a notice.
const PROFILE_MIN_PLAYS: i64 = 10;

/// One chart counts for so many notes at most, so that playing it often decides nothing.
const CHART_WEIGHT_CAP_NOTES: i64 = 500;
const MIN_CELL_NOTES: i64 = 300;
const MIN_CELL_CHARTS: i64 = 5;
const MIN_CELL_PLAYS: i64 = 5;
/// The charts and notes of a high and of a medium sample.
const HIGH_SAMPLE: (i64, i64) = (20, 3000);
const MEDIUM_SAMPLE: (i64, i64) = (10, 1000);
/// The share of false discoveries in each family of tests.
const FDR_Q: f64 = 0.1;

const PROFILE_NPS_BIN_WIDTH: i64 = 2;
const MIN_BIN_NOTES: i64 = 150;
const MIN_BIN_CHARTS: usize = 3;
const PROFILE_DENSITY_MIN_BINS: usize = 3;
const COMFORT_EX_DROP: f64 = 0.03;
const LIMIT_EX_DROP: f64 = 0.1;
const LIMIT_BP_RATE: f64 = 0.08;
const MIN_BIN_CONTEXT_NOTES: i64 = 50;

const MIN_CONTEXT_NOTES: i64 = 30;
const CONTEXT_LIFT_MIN: f64 = 1.5;
/// Keeps the logarithm finite for a chart where a tag never came up.
const CONTEXT_LIFT_PSEUDO_COUNT: f64 = 0.5;
/// How much more than the worse of its two tags a pair has to lose.
const COMBO_INTERACTION_MIN: f64 = 0.02;

const SEVERITY_NOTES_CAP: i64 = 3000;
/// What a logarithm of a lift is worth next to a share of the score.
const SEVERITY_LIFT_SCALE: f64 = 0.1;
const SEVERITY_MS_SCALE: f64 = 0.01;

const PROFILE_WEAKNESS_TOP: usize = 8;
const PROFILE_STRENGTH_TOP: usize = 5;
const P_VALUE_DECIMALS: i32 = 6;
/// All training charts count as one chart.
const TRAINING_CLUSTER: &str = "training";

/// A play that was summarized.
#[derive(Clone, Debug, Deserialize)]
pub struct ProfilePlay {
    pub chart_sha256: String,
    pub played_at: i64,
    /// Whether the chart is a training chart of the player.
    pub is_training: bool,
    pub summary: TraceSummary,
}

/// Where the plays come from.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct ProfileWindow {
    pub from_ms: i64,
    pub to_ms: i64,
    /// Plays from here on are compared with the older ones.
    pub recent_from_ms: i64,
    pub days: i64,
    /// The plays that were left out for a summary of an older version.
    pub stale: i64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    ExResidual,
    Ms,
    Ratio,
    Nps,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleLevel {
    High,
    Medium,
    Low,
    Insufficient,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct ProfileTiming {
    pub mean_ms: f64,
    pub sd_ms: f64,
    pub fast_mean_ms: f64,
    pub slow_mean_ms: f64,
    pub fast_share: f64,
}

/// One thing that was measured about a player.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ProfileCell {
    pub key: WeaknessKey,
    pub kind: WeaknessKind,
    pub value: Option<f64>,
    pub unit: Unit,
    pub ex_ratio: Option<f64>,
    pub bp_rate: Option<f64>,
    pub timing: Option<ProfileTiming>,
    pub notes: i64,
    pub charts: i64,
    pub plays: i64,
    pub auto_plays: i64,
    pub p_value: Option<f64>,
    pub q_threshold: Option<f64>,
    pub evidence: Evidence,
    pub leaning: Option<Leaning>,
    pub sample_level: SampleLevel,
    pub trend_delta: Option<f64>,
    pub interaction: Option<f64>,
}

/// A weakness or a strength as it is listed.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ProfileItem {
    pub key: WeaknessKey,
    pub value: Option<f64>,
    pub unit: Unit,
    pub evidence: Evidence,
    pub sample_level: SampleLevel,
    pub notes: i64,
    pub charts: i64,
    pub plays: i64,
    pub severity: f64,
    pub trend_delta: Option<f64>,
    pub kind: WeaknessKind,
    pub label_tags: Vec<PatternTag>,
    pub selectable_for_folder: bool,
    pub training_kinds: Vec<TrainingKind>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct WindowView {
    pub from: i64,
    pub to: i64,
    pub days: i64,
    pub plays: i64,
    pub charts: i64,
    pub notes: i64,
    pub stale: i64,
    pub auto_plays: i64,
    pub training_plays: i64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct DensityBin {
    pub from_nps: i64,
    /// Nothing for the last bin, which is open.
    pub to_nps: Option<i64>,
    pub notes: i64,
    pub charts: i64,
    pub ex_ratio: f64,
    pub ex_fit: f64,
    pub bp_rate: f64,
    pub bp_fit: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct SustainedView {
    pub value: Option<f64>,
    pub evidence: Evidence,
    pub sample_level: SampleLevel,
}

/// How dense a chart the player keeps up with.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct DensityView {
    pub curve: Vec<DensityBin>,
    pub baseline_ex: Option<f64>,
    pub comfort_nps: Option<f64>,
    pub limit_nps_ex: Option<f64>,
    pub limit_nps_bp: Option<f64>,
    pub max_seen_nps: Option<i64>,
    pub peak_seen_2s: Option<f64>,
    pub ceiling_reached_ex: bool,
    pub evidence: Evidence,
    pub sustained_minus_burst: SustainedView,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BpRunsView {
    pub longest_mean: Option<f64>,
    pub histogram: Record<String, i64>,
    pub recovery_median: Option<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct GaugeView {
    pub drops_per_play: Option<f64>,
    pub drop_mean_nps: Option<f64>,
    pub overall_mean_nps: Option<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct SoflanView {
    pub events: i64,
    pub adjusted_share: Option<f64>,
}

/// What is missing for a full profile.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileNeed {
    TracedPlays,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProfileNotice {
    pub need: ProfileNeed,
}

/// The weaknesses and strengths of a player.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WeaknessProfile {
    pub profile_version: i64,
    pub window: WindowView,
    pub density: DensityView,
    pub cells: Vec<ProfileCell>,
    pub weaknesses: Vec<ProfileItem>,
    pub strengths: Vec<ProfileItem>,
    pub bp_runs: BpRunsView,
    pub gauge: GaugeView,
    pub soflan: SoflanView,
    pub notice: Option<ProfileNotice>,
}

/// What one key measures over some plays.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Measurement {
    pub value: f64,
    pub unit: Unit,
    pub notes: i64,
    pub charts: i64,
    pub plays: i64,
    pub evidence: Evidence,
}

/// A play with something to measure.
struct MeasuredPlay<'a> {
    cluster: &'a str,
    ex_ratio: f64,
    metrics: &'a PlayMetrics,
    play: &'a ProfilePlay,
}

impl MeasuredPlay<'_> {
    fn is_auto(&self) -> bool {
        self.play.summary.scratch_auto
    }
}

type Plays<'a> = [&'a MeasuredPlay<'a>];

fn measured_plays<'a>(plays: &'a [ProfilePlay]) -> Vec<MeasuredPlay<'a>> {
    let measure = |play: &'a ProfilePlay| {
        let ProfilePlay {
            chart_sha256,
            is_training,
            summary,
            ..
        } = play;
        let metrics = summary.metrics.as_ref().filter(|metrics| metrics.overall.notes > 0)?;
        Some(MeasuredPlay {
            cluster: if *is_training { TRAINING_CLUSTER } else { chart_sha256 },
            ex_ratio: ex_ratio_of(metrics.overall.ex_score, metrics.overall.notes),
            metrics,
            play,
        })
    };
    plays.iter().filter_map(measure).collect()
}

fn ex_ratio_of(ex_score: i64, notes: i64) -> f64 {
    if notes > 0 {
        float(ex_score) / float(EX_PER_PGREAT * notes)
    } else {
        0.0
    }
}

fn weight_of(notes: i64) -> f64 {
    float(notes.min(CHART_WEIGHT_CAP_NOTES))
}

/// Groups what belongs to one chart, ordered by chart, so that the order of the plays decides little.
fn by_cluster<'a, T>(entries: &'a [(&MeasuredPlay<'_>, T)]) -> Vec<Vec<&'a (&'a MeasuredPlay<'a>, T)>> {
    let mut clusters: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    for entry in entries {
        clusters.entry(entry.0.cluster).or_default().push(entry);
    }
    clusters.into_values().collect()
}

/// What is known of some notes. The original names it the same in every place it comes from.
#[derive(Clone, Copy, Default)]
struct Counts {
    notes: i64,
    ex_score: i64,
    bp: i64,
}

impl Counts {
    fn add(self, other: Self) -> Self {
        Self {
            notes: self.notes + other.notes,
            ex_score: self.ex_score + other.ex_score,
            bp: self.bp + other.bp,
        }
    }

    fn ex_ratio(self) -> f64 {
        ex_ratio_of(self.ex_score, self.notes)
    }

    fn stored_ex_ratio(self) -> Option<f64> {
        (self.notes > 0).then(|| round_ratio(self.ex_ratio()))
    }

    fn stored_bp_rate(self) -> Option<f64> {
        (self.notes > 0).then(|| round_ratio(float(self.bp) / float(self.notes)))
    }
}

impl std::iter::Sum for Counts {
    fn sum<I: Iterator<Item = Self>>(counts: I) -> Self {
        counts.fold(Self::default(), Self::add)
    }
}

impl From<&CompactCell> for Counts {
    fn from(cell: &CompactCell) -> Self {
        Self {
            notes: cell.notes,
            ex_score: cell.ex_score,
            bp: cell.bp,
        }
    }
}

impl From<&Tally> for Counts {
    fn from(tally: &Tally) -> Self {
        Self {
            notes: tally.notes,
            ex_score: tally.ex_score,
            bp: tally.bad + tally.poor,
        }
    }
}

fn pool_moments<'a>(parts: impl IntoIterator<Item = Option<&'a TimingMoments>>) -> TimingMoments {
    parts
        .into_iter()
        .flatten()
        .fold(TimingMoments::default(), |total, part| TimingMoments {
            n: total.n + part.n,
            sum_us: total.sum_us + part.sum_us,
            sumsq_ms2: total.sumsq_ms2 + part.sumsq_ms2,
            fast_n: total.fast_n + part.fast_n,
            fast_sum_us: total.fast_sum_us + part.fast_sum_us,
            slow_n: total.slow_n + part.slow_n,
            slow_sum_us: total.slow_sum_us + part.slow_sum_us,
        })
}

fn timing_of(moments: &TimingMoments) -> Option<ProfileTiming> {
    if moments.n <= 0 {
        return None;
    }
    let mean_ms = |total: f64, notes: i64| {
        if notes > 0 {
            total / float(notes) / float(MICROS_PER_MILLI)
        } else {
            0.0
        }
    };
    let mean = mean_ms(moments.sum_us, moments.n);
    Some(ProfileTiming {
        mean_ms: round_ratio(mean),
        sd_ms: round_ratio((moments.sumsq_ms2 / float(moments.n) - mean * mean).max(0.0).sqrt()),
        fast_mean_ms: round_ratio(mean_ms(moments.fast_sum_us, moments.fast_n)),
        slow_mean_ms: round_ratio(mean_ms(moments.slow_sum_us, moments.slow_n)),
        fast_share: round_ratio(float(moments.fast_n) / float(moments.n)),
    })
}

/// A cell before its test.
struct Draft {
    key: WeaknessKey,
    unit: Unit,
    /// Shown instead of the estimate.
    display: Option<f64>,
    clusters: Vec<Cluster>,
    notes: i64,
    plays: i64,
    auto_plays: i64,
    ex_ratio: Option<f64>,
    bp_rate: Option<f64>,
    timing: Option<ProfileTiming>,
    min_notes: i64,
    /// Whether it is listed at all.
    is_candidate: bool,
}

impl Draft {
    fn new(key: WeaknessKey, unit: Unit, clusters: Vec<Cluster>) -> Self {
        Self {
            key,
            unit,
            display: None,
            clusters,
            notes: 0,
            plays: 0,
            auto_plays: 0,
            ex_ratio: None,
            bp_rate: None,
            timing: None,
            min_notes: MIN_CELL_NOTES,
            is_candidate: true,
        }
    }

    fn charts(&self) -> i64 {
        count(self.clusters.len())
    }

    fn has_sample(&self) -> bool {
        self.notes >= self.min_notes && self.charts() >= MIN_CELL_CHARTS && self.plays >= MIN_CELL_PLAYS
    }
}

/// The plays that say something about a key, and how many do not because the game played the scratch.
fn scope_of<'a>(plays: &Plays<'a>, key: WeaknessKey) -> (Vec<&'a MeasuredPlay<'a>>, i64) {
    let kept: Vec<_> = plays.iter().copied().filter(|play| !(key.is_scratch() && play.is_auto())).collect();
    let auto_plays = count(plays.len() - kept.len());
    (kept, auto_plays)
}

/// Compares the notes of a group with the whole plays they are from, so that hard charts do not count against it.
fn residual_cell(key: WeaknessKey, plays: &Plays<'_>, counts_of: impl Fn(&PlayMetrics) -> Option<Counts>) -> Draft {
    let (plays, auto_plays) = scope_of(plays, key);
    let used: Vec<_> = plays
        .into_iter()
        .filter_map(|play| Some((play, counts_of(play.metrics).filter(|counts| counts.notes > 0)?)))
        .collect();
    let clusters = by_cluster(&used).into_iter().map(|entries| {
        let counts: Counts = entries.iter().map(|(_, counts)| *counts).sum();
        let baseline = sum(entries.iter().map(|(play, counts)| float(counts.notes) * play.ex_ratio));
        Cluster {
            value: counts.ex_ratio() - baseline / float(counts.notes),
            weight: weight_of(counts.notes),
        }
    });
    let total: Counts = used.iter().map(|(_, counts)| *counts).sum();
    Draft {
        notes: total.notes,
        plays: count(used.len()),
        auto_plays,
        ex_ratio: total.stored_ex_ratio(),
        bp_rate: total.stored_bp_rate(),
        ..Draft::new(key, Unit::ExResidual, clusters.collect())
    }
}

/// Adds how early or late the notes of a cell are.
fn with_timing(draft: Draft, plays: &Plays<'_>, moments_of: impl Fn(&PlayMetrics) -> Option<&TimingMoments>) -> Draft {
    let (plays, _) = scope_of(plays, draft.key);
    Draft {
        timing: timing_of(&pool_moments(plays.into_iter().map(|play| moments_of(play.metrics)))),
        ..draft
    }
}

/// Compares how early or late the notes of a tag are with the whole plays.
fn timing_cell(tag: PatternTag, plays: &Plays<'_>) -> Draft {
    let key = WeaknessKey::Timing(tag);
    let (plays, auto_plays) = scope_of(plays, key);
    let used: Vec<_> = plays
        .into_iter()
        .filter_map(|play| Some((play, play.metrics.timing_by_tag.get(&tag).filter(|moments| moments.n > 0)?)))
        .collect();
    let clusters = by_cluster(&used).into_iter().filter_map(|entries| {
        let tagged = pool_moments(entries.iter().map(|(_, moments)| Some(*moments)));
        // Each note is in one hand. Every play is added up before the plays are, as in the original.
        let whole: Vec<_> = entries
            .iter()
            .map(|(play, _)| pool_moments(Hand::VARIANTS.iter().map(|hand| play.metrics.timing_by_hand.get(hand))))
            .collect();
        let whole = pool_moments(whole.iter().map(Some));
        (whole.n > 0).then(|| Cluster {
            value: (tagged.sum_us / float(tagged.n) - whole.sum_us / float(whole.n)) / float(MICROS_PER_MILLI),
            weight: weight_of(tagged.n),
        })
    });
    let pooled = pool_moments(used.iter().map(|(_, moments)| Some(*moments)));
    Draft {
        notes: pooled.n,
        plays: count(used.len()),
        auto_plays,
        timing: timing_of(&pooled),
        ..Draft::new(key, Unit::Ms, clusters.collect())
    }
}

/// Compares the notes after a tempo change with those before it.
fn soflan_cell(part: SoflanPart, plays: &Plays<'_>) -> Draft {
    let used: Vec<_> = plays
        .iter()
        .filter_map(|play| {
            let phases = &play.metrics.soflan_phase;
            let during = match part {
                SoflanPart::After => &phases.after,
                SoflanPart::Settled => &phases.settled,
            };
            (phases.before.notes > 0 && during.notes > 0).then(|| (*play, (Counts::from(&phases.before), Counts::from(during))))
        })
        .collect();
    let clusters = by_cluster(&used).into_iter().map(|entries| {
        let before: Counts = entries.iter().map(|(_, (before, _))| *before).sum();
        let during: Counts = entries.iter().map(|(_, (_, during))| *during).sum();
        Cluster {
            value: during.ex_ratio() - before.ex_ratio(),
            weight: weight_of(during.notes),
        }
    });
    let during: Counts = used.iter().map(|(_, (_, during))| *during).sum();
    Draft {
        notes: during.notes,
        plays: count(used.len()),
        ex_ratio: during.stored_ex_ratio(),
        bp_rate: during.stored_bp_rate(),
        ..Draft::new(WeaknessKey::Soflan(part), Unit::Ratio, clusters.collect())
    }
}

/// How much worse plays end than they begin.
fn fatigue_cell(plays: &Plays<'_>) -> Draft {
    let used: Vec<_> = plays
        .iter()
        .filter_map(|play| Some((*play, (play.metrics.fatigue.delta?, play.metrics.overall.notes))))
        .collect();
    let clusters = by_cluster(&used).into_iter().map(|entries| {
        let notes = entries.iter().map(|(_, (_, notes))| notes).sum();
        Cluster {
            value: sum(entries.iter().map(|(_, (delta, notes))| delta * float(*notes))) / float(notes),
            weight: weight_of(notes),
        }
    });
    Draft {
        notes: used.iter().map(|(_, (_, notes))| notes).sum(),
        plays: count(used.len()),
        ..Draft::new(WeaknessKey::Fatigue, Unit::Ratio, clusters.collect())
    }
}

#[derive(Clone, Copy, Default)]
struct BinCounts {
    all: Counts,
    burst: Counts,
    sustained: Counts,
}

/// The lower edge that the key of a stored bin starts with.
fn stored_bin(key: &str) -> i64 {
    key.trim_end_matches('+').parse().unwrap_or_default()
}

/// The densities of a play in the wider bins of the profile.
fn play_bins(metrics: &PlayMetrics) -> BTreeMap<i64, BinCounts> {
    let mut bins: BTreeMap<i64, BinCounts> = BTreeMap::new();
    for (key, cell) in metrics.by_nps.iter() {
        let bin = bins
            .entry((stored_bin(key) / PROFILE_NPS_BIN_WIDTH * PROFILE_NPS_BIN_WIDTH).min(NPS_BIN_TOP))
            .or_default();
        bin.all = bin.all.add((&cell.all).into());
        bin.burst = bin.burst.add((&cell.burst).into());
        bin.sustained = bin.sustained.add((&cell.sustained).into());
    }
    bins
}

/// Compares sustained density with bursts of the same density.
fn sustained_cell(plays: &Plays<'_>) -> Draft {
    let used: Vec<_> = plays.iter().map(|play| (*play, play_bins(play.metrics))).collect();
    let mut pooled: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
    for (bin, counts) in used.iter().flat_map(|(_, bins)| bins) {
        let (burst, sustained) = pooled.entry(*bin).or_default();
        *burst += counts.burst.notes;
        *sustained += counts.sustained.notes;
    }
    pooled.retain(|_, (burst, sustained)| *burst >= MIN_BIN_CONTEXT_NOTES && *sustained >= MIN_BIN_CONTEXT_NOTES);
    let rows = by_cluster(&used).into_iter().filter_map(|entries| {
        let rows: Vec<(f64, i64)> = pooled
            .keys()
            .filter_map(|bin| {
                let counts = || entries.iter().filter_map(|(_, bins)| bins.get(bin));
                let burst: Counts = counts().map(|counts| counts.burst).sum();
                let sustained: Counts = counts().map(|counts| counts.sustained).sum();
                (burst.notes > 0 && sustained.notes > 0).then(|| (sustained.ex_ratio() - burst.ex_ratio(), burst.notes + sustained.notes))
            })
            .collect();
        let notes: i64 = rows.iter().map(|(_, notes)| notes).sum();
        (notes > 0).then(|| {
            let cluster = Cluster {
                value: sum(rows.iter().map(|(difference, notes)| difference * float(*notes))) / float(notes),
                weight: weight_of(notes),
            };
            (cluster, notes)
        })
    });
    let (clusters, notes): (Vec<_>, Vec<i64>) = rows.unzip();
    let has_both = |bins: &BTreeMap<i64, BinCounts>| {
        let mut counts = pooled.keys().filter_map(|bin| bins.get(bin));
        counts.any(|counts| counts.burst.notes > 0 && counts.sustained.notes > 0)
    };
    Draft {
        notes: notes.into_iter().sum(),
        plays: count(used.iter().filter(|(_, bins)| has_both(bins)).count()),
        ..Draft::new(WeaknessKey::Density(DensityPart::Sustained), Unit::Ratio, clusters)
    }
}

/// How often a tag comes up where something went wrong, and at all.
#[derive(Clone, Copy, Default)]
struct ContextCounts {
    context_tag: i64,
    context_notes: i64,
    tag_notes: i64,
    all_notes: i64,
}

impl std::iter::Sum for ContextCounts {
    fn sum<I: Iterator<Item = Self>>(counts: I) -> Self {
        counts.fold(Self::default(), |total, part| Self {
            context_tag: total.context_tag + part.context_tag,
            context_notes: total.context_notes + part.context_notes,
            tag_notes: total.tag_notes + part.tag_notes,
            all_notes: total.all_notes + part.all_notes,
        })
    }
}

impl ContextCounts {
    /// How many times more often the tag comes up there.
    fn lift(self) -> f64 {
        if self.context_notes > 0 && self.tag_notes > 0 && self.all_notes > 0 {
            float(self.context_tag) / float(self.context_notes) / (float(self.tag_notes) / float(self.all_notes))
        } else {
            0.0
        }
    }

    fn log_lift(self) -> f64 {
        let share = |part: i64, whole: i64| (float(part) + CONTEXT_LIFT_PSEUDO_COUNT) / float(whole + 1);
        (share(self.context_tag, self.context_notes) / share(self.tag_notes, self.all_notes)).ln()
    }
}

/// Compares how often a tag comes up where something went wrong with how often it does at all.
fn context_cell(
    key: WeaknessKey,
    tag: PatternTag,
    plays: &Plays<'_>,
    context_of: impl Fn(&PlayMetrics) -> (&Record<PatternTag, i64>, i64),
) -> Draft {
    let (plays, auto_plays) = scope_of(plays, key);
    let mut used: Vec<_> = plays
        .into_iter()
        .map(|play| {
            let (tags, context_notes) = context_of(play.metrics);
            let counts = ContextCounts {
                context_tag: tags.get(&tag).copied().unwrap_or_default(),
                context_notes,
                tag_notes: play.metrics.by_tag.get(&tag).map_or(0, |tally| tally.notes),
                all_notes: play.metrics.overall.notes,
            };
            (play, counts)
        })
        .collect();
    let total: ContextCounts = used.iter().map(|(_, counts)| *counts).sum();
    used.retain(|(_, counts)| counts.context_notes > 0);
    let clusters = by_cluster(&used).into_iter().map(|entries| {
        let counts: ContextCounts = entries.iter().map(|(_, counts)| *counts).sum();
        Cluster {
            value: counts.log_lift(),
            weight: weight_of(counts.context_notes),
        }
    });
    Draft {
        display: Some(round_ratio(total.lift())),
        notes: total.context_tag,
        plays: count(used.len()),
        auto_plays,
        min_notes: MIN_CONTEXT_NOTES,
        is_candidate: total.context_tag >= MIN_CONTEXT_NOTES && total.lift() >= CONTEXT_LIFT_MIN,
        ..Draft::new(key, Unit::Ratio, clusters.collect())
    }
}

/// Every cell in the order it is listed in.
fn draft_cells(plays: &Plays<'_>) -> Vec<Draft> {
    let key_plays: Vec<_> = plays.iter().copied().filter(|play| !play.is_auto()).collect();
    let tags = || PatternTag::VARIANTS.iter().copied();
    let counts = |cell: Option<&CompactCell>| cell.map(Counts::from);
    let tallies = |tally: Option<&Tally>| tally.map(Counts::from);
    let mut drafts: Vec<Draft> = Vec::new();
    drafts.extend(tags().map(|tag| residual_cell(WeaknessKey::Tag(tag), plays, |metrics| tallies(metrics.by_tag.get(&tag)))));
    drafts.extend(COMBO_TAGS.map(|tag| residual_cell(WeaknessKey::Solo(tag), plays, |metrics| counts(metrics.by_tag_solo.get(&tag)))));
    drafts
        .extend(Combo::all().map(|combo| residual_cell(WeaknessKey::Combo(combo), plays, |metrics| counts(metrics.by_combo.get(&combo)))));
    drafts.extend((0..).zip(LANE_NAMES).map(|(lane, name)| {
        let draft = residual_cell(WeaknessKey::Lane(lane), plays, |metrics| tallies(metrics.by_lane.get(name)));
        with_timing(draft, plays, |metrics| {
            metrics.timing_by_lane.get(name).map(|timing| &timing.moments)
        })
    }));
    drafts.extend(Hand::VARIANTS.iter().map(|hand| {
        let draft = residual_cell(WeaknessKey::Hand(*hand), plays, |metrics| counts(metrics.by_hand.get(hand)));
        with_timing(draft, plays, |metrics| metrics.timing_by_hand.get(hand))
    }));
    drafts.extend(tags().map(|tag| timing_cell(tag, plays)));
    drafts.extend(
        BpmBand::VARIANTS
            .iter()
            .map(|band| residual_cell(WeaknessKey::Bpm(*band), plays, |metrics| counts(metrics.by_bpm_band.get(band)))),
    );
    drafts.extend([SoflanPart::After, SoflanPart::Settled].map(|part| soflan_cell(part, plays)));
    drafts.push(fatigue_cell(plays));
    drafts.push(sustained_cell(&key_plays));
    drafts.extend(tags().map(|tag| {
        context_cell(WeaknessKey::BpContext(tag), tag, plays, |metrics| {
            (&metrics.bp_runs.context_tags, metrics.bp_runs.context_notes)
        })
    }));
    drafts.extend(tags().map(|tag| {
        context_cell(WeaknessKey::GaugeContext(tag), tag, plays, |metrics| {
            (&metrics.gauge_drop_tag_totals, metrics.gauge_drop_notes)
        })
    }));
    drafts.retain(|draft| draft.notes > 0);
    drafts
}

fn sample_level(is_sampled: bool, charts: i64, notes: i64) -> SampleLevel {
    let reaches = |(min_charts, min_notes): (i64, i64)| charts >= min_charts && notes >= min_notes;
    if !is_sampled {
        SampleLevel::Insufficient
    } else if reaches(HIGH_SAMPLE) {
        SampleLevel::High
    } else if reaches(MEDIUM_SAMPLE) {
        SampleLevel::Medium
    } else {
        SampleLevel::Low
    }
}

/// Which way a cell leans that has passed its test. Timing that is off either way is a habit to train, never a strength.
fn leaning_of(kind: WeaknessKind, evidence: Evidence, estimate: Option<f64>) -> Option<Leaning> {
    let estimate = estimate.filter(|estimate| evidence == Evidence::Strong && !is_same(*estimate, 0.0))?;
    match kind {
        WeaknessKind::Timing => Some(Leaning::Weakness),
        WeaknessKind::BpContext | WeaknessKind::GaugeContext => (estimate > 0.0).then_some(Leaning::Weakness),
        _ if estimate < 0.0 => Some(Leaning::Weakness),
        _ => Some(Leaning::Strength),
    }
}

fn severity_of(draft: &Draft, estimate: f64) -> f64 {
    let scale = match draft.unit {
        _ if draft.key.kind().is_context() => SEVERITY_LIFT_SCALE,
        Unit::Ms => SEVERITY_MS_SCALE,
        Unit::ExResidual | Unit::Ratio | Unit::Nps => 1.0,
    };
    let share = float(draft.notes.min(SEVERITY_NOTES_CAP)) / float(SEVERITY_NOTES_CAP);
    round_ratio(estimate.abs() * scale * share.sqrt())
}

type Estimates = HashMap<WeaknessKey, f64>;

/// The estimates of the cells with a sample, which the trend compares.
fn estimates_of(plays: &Plays<'_>) -> Estimates {
    draft_cells(plays)
        .into_iter()
        .filter(Draft::has_sample)
        .filter_map(|draft| Some((draft.key, cluster_robust_test(&draft.clusters).estimate?)))
        .collect()
}

struct Tested {
    draft: Draft,
    test: ClusterTest,
    correction: Option<Correction>,
}

struct FinishedCell {
    cell: ProfileCell,
    severity: f64,
}

/// Tests the cells that are listed. Timing is a family of its own, as it is measured in another way.
fn test_cells(drafts: Vec<Draft>) -> Vec<Tested> {
    let mut tested: Vec<_> = drafts
        .into_iter()
        .filter(|draft| draft.is_candidate)
        .map(|draft| Tested {
            test: cluster_robust_test(&draft.clusters),
            correction: None,
            draft,
        })
        .collect();
    for is_timing in [false, true] {
        let mut members: Vec<_> = tested
            .iter_mut()
            .filter(|entry| entry.draft.has_sample() && (entry.draft.key.kind() == WeaknessKind::Timing) == is_timing)
            .collect();
        let p_values: Vec<_> = members.iter().map(|entry| entry.test.p_value).collect();
        for (entry, correction) in members.iter_mut().zip(benjamini_hochberg(&p_values, FDR_Q)) {
            entry.correction = Some(correction);
        }
    }
    tested
}

fn finish_cells(drafts: Vec<Draft>, recent: &Estimates, older: &Estimates) -> Vec<FinishedCell> {
    let tested = test_cells(drafts);
    let estimates: Estimates = tested
        .iter()
        .filter_map(|entry| Some((entry.draft.key, entry.test.estimate?)))
        .collect();
    let finish = |Tested { draft, test, correction }: Tested| {
        let kind = draft.key.kind();
        let is_sampled = correction.is_some();
        let evidence = match correction {
            None => Evidence::Insufficient,
            Some(correction) if correction.has_passed => Evidence::Strong,
            Some(_) => Evidence::Uncertain,
        };
        let interaction = || {
            let WeaknessKey::Combo(Combo { first, second }) = draft.key else {
                return None;
            };
            let first = estimates.get(&WeaknessKey::Tag(first))?;
            let second = estimates.get(&WeaknessKey::Tag(second))?;
            Some(round_ratio(test.estimate? - first.min(*second)))
        };
        let cell = ProfileCell {
            key: draft.key,
            kind,
            value: draft.display.or(test.estimate.map(round_ratio)),
            unit: draft.unit,
            ex_ratio: draft.ex_ratio,
            bp_rate: draft.bp_rate,
            timing: draft.timing,
            notes: draft.notes,
            charts: draft.charts(),
            plays: draft.plays,
            auto_plays: draft.auto_plays,
            p_value: is_sampled.then(|| round_to_decimals(test.p_value, P_VALUE_DECIMALS)),
            q_threshold: correction.map(|correction| round_to_decimals(correction.threshold, P_VALUE_DECIMALS)),
            evidence,
            leaning: leaning_of(kind, evidence, test.estimate),
            sample_level: sample_level(is_sampled, draft.charts(), draft.notes),
            trend_delta: recent
                .get(&draft.key)
                .zip(older.get(&draft.key))
                .map(|(recent, older)| round_ratio(recent - older)),
            interaction: interaction(),
        };
        FinishedCell {
            cell,
            severity: test.estimate.map_or(0.0, |estimate| severity_of(&draft, estimate)),
        }
    };
    tested.into_iter().map(finish).collect()
}

#[derive(Clone, Copy)]
struct Sample {
    notes: i64,
    charts: i64,
    plays: i64,
}

/// The density view without its comparison of sustained density.
struct DensityLimit {
    curve: Vec<DensityBin>,
    baseline_ex: Option<f64>,
    comfort_nps: Option<f64>,
    limit_nps_ex: Option<f64>,
    limit_nps_bp: Option<f64>,
    max_seen_nps: Option<i64>,
    peak_seen_2s: Option<f64>,
    ceiling_reached_ex: bool,
    evidence: Evidence,
    severity: f64,
    sample: Sample,
}

/// The densest bin that the first half of the notes reaches.
fn median_bin(bins: &BTreeMap<i64, (Counts, HashSet<&str>)>) -> Option<i64> {
    let all: i64 = bins.values().map(|(counts, _)| counts.notes).sum();
    let mut reached = 0;
    bins.iter()
        .find(|(_, (counts, _))| {
            reached += counts.notes;
            reached * 2 >= all
        })
        .map(|(bin, _)| *bin)
}

/// Finds how dense a chart may be before the player falls behind, by a curve that only goes down with density.
fn density_limit(plays: &Plays<'_>) -> DensityLimit {
    let mut bins: BTreeMap<i64, (Counts, HashSet<&str>)> = BTreeMap::new();
    for play in plays {
        for (bin, counts) in play_bins(play.metrics) {
            let (total, clusters) = bins.entry(bin).or_default();
            *total = total.add(counts.all);
            clusters.insert(play.cluster);
        }
    }
    let used: Vec<_> = bins
        .iter()
        .filter(|(_, (counts, clusters))| counts.notes >= MIN_BIN_NOTES && clusters.len() >= MIN_BIN_CHARTS)
        .map(|(bin, (counts, clusters))| (*bin, *counts, count(clusters.len())))
        .collect();
    let ex_ratios: Vec<_> = used.iter().map(|(_, counts, _)| counts.ex_ratio()).collect();
    let bp_rates: Vec<_> = used.iter().map(|(_, counts, _)| float(counts.bp) / float(counts.notes)).collect();
    let weights: Vec<_> = used.iter().map(|(_, counts, _)| float(counts.notes)).collect();
    let ex_fit = isotonic_regression(&ex_ratios, &weights, Monotone::Decreasing);
    let bp_fit = isotonic_regression(&bp_rates, &weights, Monotone::Increasing);
    let curve: Vec<_> = used
        .iter()
        .enumerate()
        .map(|(at, (from_nps, counts, charts))| DensityBin {
            from_nps: *from_nps,
            to_nps: (*from_nps < NPS_BIN_TOP).then_some(from_nps + PROFILE_NPS_BIN_WIDTH),
            notes: counts.notes,
            charts: *charts,
            ex_ratio: round_ratio(ex_ratios[at]),
            ex_fit: round_ratio(ex_fit[at]),
            bp_rate: round_ratio(bp_rates[at]),
            bp_fit: round_ratio(bp_fit[at]),
        })
        .collect();

    // What the player reaches at the densities that half of the notes have.
    let below = median_bin(&bins).map_or(0, |median| used.iter().take_while(|(bin, ..)| *bin <= median).count());
    let below_notes = sum(weights[..below].iter().copied());
    let baseline =
        (below_notes > 0.0).then(|| sum(ex_ratios[..below].iter().zip(&weights).map(|(ratio, weight)| ratio * weight)) / below_notes);

    let points = |fit: &[f64]| -> Vec<CurvePoint> {
        let middle = |bin: &DensityBin| float(bin.from_nps + bin.to_nps.unwrap_or(bin.from_nps)) * 0.5;
        curve.iter().zip(fit).map(|(bin, y)| CurvePoint { x: middle(bin), y: *y }).collect()
    };
    let limit_ex = baseline.and_then(|baseline| first_crossing(&points(&ex_fit), baseline - LIMIT_EX_DROP, Monotone::Decreasing));
    let limit_bp = first_crossing(&points(&bp_fit), LIMIT_BP_RATE, Monotone::Increasing);
    let [limit_nps_ex, limit_nps_bp] =
        [limit_ex, limit_bp].map(|limit| limit.map(|limit| round_to_decimals(limit.x, NPS_SUMMARY_DECIMALS)));
    let comfort_nps = baseline
        .and_then(|baseline| ex_fit.iter().rposition(|fit| *fit >= baseline - COMFORT_EX_DROP))
        .map(|at| float(curve[at].to_nps.unwrap_or(curve[at].from_nps)))
        .map(|edge| [limit_nps_ex, limit_nps_bp].into_iter().flatten().fold(edge, f64::min));

    let charts = count(plays.iter().map(|play| play.cluster).collect::<HashSet<_>>().len());
    let evidence = if used.len() < PROFILE_DENSITY_MIN_BINS {
        Evidence::Insufficient
    } else if limit_ex.is_some_and(|limit| limit.index > 0) && charts >= MIN_CELL_CHARTS {
        Evidence::Strong
    } else {
        Evidence::Uncertain
    };
    DensityLimit {
        baseline_ex: baseline.map(round_ratio),
        comfort_nps,
        limit_nps_ex,
        limit_nps_bp,
        max_seen_nps: curve.last().map(|bin| bin.from_nps),
        peak_seen_2s: plays
            .iter()
            .map(|play| play.metrics.peak_nps.over_2000)
            .reduce(f64::max)
            .map(|peak| round_to_decimals(peak, PEAK_NPS_DECIMALS)),
        ceiling_reached_ex: limit_ex.is_some(),
        evidence,
        severity: baseline
            .zip(ex_fit.last())
            .map_or(0.0, |(baseline, last)| round_ratio((baseline - last).max(0.0))),
        sample: Sample {
            notes: plays.iter().map(|play| play.metrics.overall.notes).sum(),
            charts,
            plays: count(plays.len()),
        },
        curve,
    }
}

impl From<&FinishedCell> for ProfileItem {
    fn from(FinishedCell { cell, severity }: &FinishedCell) -> Self {
        Self {
            key: cell.key,
            value: cell.value,
            unit: cell.unit,
            evidence: cell.evidence,
            sample_level: cell.sample_level,
            notes: cell.notes,
            charts: cell.charts,
            plays: cell.plays,
            severity: *severity,
            trend_delta: cell.trend_delta,
            kind: cell.kind,
            label_tags: cell.key.tags(),
            selectable_for_folder: cell.kind.is_folder_selectable(),
            training_kinds: training_kinds(cell.key),
        }
    }
}

const DENSITY_LIMIT: WeaknessKey = WeaknessKey::Density(DensityPart::Limit);

fn density_item(density: &DensityLimit, trend_delta: Option<f64>) -> ProfileItem {
    let Sample { notes, charts, plays } = density.sample;
    ProfileItem {
        key: DENSITY_LIMIT,
        value: density.limit_nps_ex,
        unit: Unit::Nps,
        evidence: density.evidence,
        sample_level: sample_level(true, charts, notes),
        notes,
        charts,
        plays,
        severity: density.severity,
        trend_delta,
        kind: DENSITY_LIMIT.kind(),
        label_tags: DENSITY_LIMIT.tags(),
        selectable_for_folder: DENSITY_LIMIT.kind().is_folder_selectable(),
        training_kinds: training_kinds(DENSITY_LIMIT),
    }
}

/// The items with the highest severity. Between equals the text of the key decides.
fn top_items(mut items: Vec<ProfileItem>, limit: usize) -> Vec<ProfileItem> {
    items.sort_by_cached_key(|item| item.key.to_string());
    items.sort_by(|left, right| ascending(&right.severity, &left.severity));
    items.truncate(limit);
    items
}

fn median(mut values: Vec<i64>) -> Option<f64> {
    values.sort_unstable();
    let middle = values.len() / 2;
    let upper = float(*values.get(middle)?);
    Some(if values.len() % 2 == 1 {
        upper
    } else {
        f64::midpoint(float(values[middle - 1]), upper)
    })
}

fn bp_runs_view(plays: &Plays<'_>) -> BpRunsView {
    let entries: Vec<_> = plays.iter().map(|play| (*play, ())).collect();
    let means: Vec<_> = by_cluster(&entries)
        .into_iter()
        .map(|entries| {
            let longest = entries.iter().map(|(play, ())| play.metrics.bp_runs.longest).sum();
            float(longest) / float(count(entries.len()))
        })
        .collect();
    let mut histogram: Record<String, i64> = Record::default();
    let runs = || plays.iter().map(|play| &play.metrics.bp_runs);
    for (bucket, notes) in runs().flat_map(|runs| runs.histogram.iter()) {
        *histogram.get_or_insert_with(bucket.clone(), || 0) += notes;
    }
    BpRunsView {
        longest_mean: (!means.is_empty())
            .then(|| round_to_decimals(sum(means.iter().copied()) / float(count(means.len())), NPS_SUMMARY_DECIMALS)),
        histogram,
        recovery_median: median(runs().flat_map(|runs| &runs.runs).filter_map(|run| run.recovery_notes).collect()),
    }
}

fn gauge_view(plays: &Plays<'_>) -> GaugeView {
    let contexts = || plays.iter().flat_map(|play| &play.metrics.gauge_drop_contexts);
    let context_notes: i64 = contexts().map(|context| context.chart_notes).sum();
    let bins = |play: &MeasuredPlay<'_>| {
        // The middle of each bin stands for its notes. The last one is open and starts with its lower edge.
        let entries = play.metrics.by_nps.iter().map(|(key, cell)| {
            let lower = stored_bin(key);
            let middle = if lower >= NPS_BIN_TOP { float(lower) } else { float(lower) + 0.5 };
            (cell.all.notes, middle * float(cell.all.notes))
        });
        entries.fold((0, 0.0), |(notes, total), (more, nps)| (notes + more, total + nps))
    };
    let nps: Vec<_> = plays.iter().map(|play| bins(play)).collect();
    let nps_notes: i64 = nps.iter().map(|(notes, _)| notes).sum();
    let mean = |total: f64, notes: i64| (notes > 0).then(|| round_to_decimals(total / float(notes), NPS_SUMMARY_DECIMALS));
    let drops: usize = plays.iter().map(|play| play.play.summary.gauge.drops.len()).sum();
    GaugeView {
        drops_per_play: (!plays.is_empty()).then(|| round_ratio(float(count(drops)) / float(count(plays.len())))),
        drop_mean_nps: mean(
            sum(contexts().map(|context| context.mean_nps * float(context.chart_notes))),
            context_notes,
        ),
        overall_mean_nps: mean(sum(nps.iter().map(|(_, total)| *total)), nps_notes),
    }
}

fn soflan_view(plays: &Plays<'_>) -> SoflanView {
    let adjusts = || plays.iter().map(|play| play.play.summary.speed.soflan_adjust);
    let events = adjusts().map(|adjust| adjust.events).sum();
    let adjusted = adjusts().map(|adjust| adjust.adjusted).sum();
    SoflanView {
        events,
        adjusted_share: (events > 0).then(|| round_ratio(float(adjusted) / float(events))),
    }
}

/// Whether a pair of tags is worse than its tags are on their own. Other cells always are something of their own.
fn is_own_weakness(cell: &ProfileCell) -> bool {
    cell.kind != WeaknessKind::Combo || cell.interaction.is_some_and(|interaction| interaction <= -COMBO_INTERACTION_MIN)
}

fn build_profile(plays: &[ProfilePlay], window: &ProfileWindow) -> (WeaknessProfile, DensityLimit) {
    let measured = measured_plays(plays);
    let all: Vec<_> = measured.iter().collect();
    let (recent, older): (Vec<_>, Vec<_>) = all.iter().partition(|play| play.play.played_at >= window.recent_from_ms);
    let limit_of = |plays: &Plays<'_>| density_limit(&plays.iter().copied().filter(|play| !play.is_auto()).collect::<Vec<_>>());
    let cells = finish_cells(draft_cells(&all), &estimates_of(&recent), &estimates_of(&older));

    let density = limit_of(&all);
    let trend_limit = |plays: &Plays<'_>| {
        let limit = limit_of(plays);
        limit.limit_nps_ex.filter(|_| limit.evidence != Evidence::Insufficient)
    };
    let density_trend = trend_limit(&recent)
        .zip(trend_limit(&older))
        .map(|(recent, older)| round_to_decimals(recent - older, NPS_SUMMARY_DECIMALS));

    let leaning = |leaning: Leaning| cells.iter().filter(move |entry| entry.cell.leaning == Some(leaning));
    let mut weaknesses: Vec<ProfileItem> = leaning(Leaning::Weakness)
        .filter(|entry| is_own_weakness(&entry.cell))
        .map(ProfileItem::from)
        .collect();
    if density.evidence == Evidence::Strong {
        weaknesses.push(density_item(&density, density_trend));
    }
    let strengths = leaning(Leaning::Strength).map(ProfileItem::from).collect();
    let sustained = cells
        .iter()
        .map(|entry| &entry.cell)
        .find(|cell| cell.key == WeaknessKey::Density(DensityPart::Sustained));

    let plays_measured = count(all.len());
    let charts: HashSet<_> = all.iter().map(|play| &play.play.chart_sha256).collect();
    let profile = WeaknessProfile {
        profile_version: PROFILE_VERSION,
        window: WindowView {
            from: window.from_ms,
            to: window.to_ms,
            days: window.days,
            plays: plays_measured,
            charts: count(charts.len()),
            notes: all.iter().map(|play| play.metrics.overall.notes).sum(),
            stale: window.stale,
            auto_plays: count(all.iter().filter(|play| play.is_auto()).count()),
            training_plays: count(all.iter().filter(|play| play.play.is_training).count()),
        },
        density: DensityView {
            curve: density.curve.clone(),
            baseline_ex: density.baseline_ex,
            comfort_nps: density.comfort_nps,
            limit_nps_ex: density.limit_nps_ex,
            limit_nps_bp: density.limit_nps_bp,
            max_seen_nps: density.max_seen_nps,
            peak_seen_2s: density.peak_seen_2s,
            ceiling_reached_ex: density.ceiling_reached_ex,
            evidence: density.evidence,
            sustained_minus_burst: SustainedView {
                value: sustained.and_then(|cell| cell.value),
                evidence: sustained.map_or(Evidence::Insufficient, |cell| cell.evidence),
                sample_level: sustained.map_or(SampleLevel::Insufficient, |cell| cell.sample_level),
            },
        },
        weaknesses: top_items(weaknesses, PROFILE_WEAKNESS_TOP),
        strengths: top_items(strengths, PROFILE_STRENGTH_TOP),
        bp_runs: bp_runs_view(&all),
        gauge: gauge_view(&all),
        soflan: soflan_view(&all),
        notice: (plays_measured < PROFILE_MIN_PLAYS).then_some(ProfileNotice {
            need: ProfileNeed::TracedPlays,
        }),
        cells: cells.into_iter().map(|entry| entry.cell).collect(),
    };
    (profile, density)
}

/// Works out the weaknesses and strengths of a player from the plays of a window. The same plays give the same profile in any order.
pub fn compute_weakness_profile(plays: &[ProfilePlay], window: &ProfileWindow) -> WeaknessProfile {
    build_profile(plays, window).0
}

/// Measures some keys over some plays. A key that names nothing, or has no sample, has no measurement.
pub fn measure_profile_keys(plays: &[ProfilePlay], window: &ProfileWindow, keys: &[&str]) -> Record<String, Option<Measurement>> {
    let (profile, density) = build_profile(plays, window);
    let measure = |key: &str| {
        let key: WeaknessKey = key.parse().ok()?;
        if key == DENSITY_LIMIT {
            let Sample { notes, charts, plays } = density.sample;
            return Some(Measurement {
                value: density.limit_nps_ex.filter(|_| density.evidence != Evidence::Insufficient)?,
                unit: Unit::Nps,
                notes,
                charts,
                plays,
                evidence: density.evidence,
            });
        }
        let cell = profile
            .cells
            .iter()
            .find(|cell| cell.key == key && cell.evidence != Evidence::Insufficient)?;
        Some(Measurement {
            value: cell.value?,
            unit: cell.unit,
            notes: cell.notes,
            charts: cell.charts,
            plays: cell.plays,
            evidence: cell.evidence,
        })
    };
    let mut measurements = Record::default();
    for key in keys {
        measurements.get_or_insert_with((*key).to_owned(), || measure(key));
    }
    measurements
}
