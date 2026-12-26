use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use strum::{EnumString, VariantArray};

use super::{
    constants::{
        ANALYSIS_VERSION, BpmBand, CHART_COMBO_TOP, CHART_NPS_HIGH, CHART_NPS_MEDIAN, MICROS_PER_MILLI, MICROS_PER_SECOND,
        NPS_SUMMARY_DECIMALS, PEAK_NPS_DECIMALS, SCRATCH_LANE, SUSTAIN_GAP_MAX_US,
    },
    local_density::{DensityContext, local_densities},
    number::{ascending, count, deserialize_integers, float, nearest_rank, round_ratio, round_to_decimals, whole},
    pattern_tags::{
        LAYOUT_DEPENDENT_TAGS, Note, NoteKind, Pattern, PatternTag, TagSet, TempoLookup, TempoPoint, classify_pattern, count_soflan_events,
        density_window_counts,
    },
    play_cells::TagCounts,
    play_metrics::Layout,
    record::Record,
    tag_combos::{Combo, combos_of},
};
use crate::javascript::number::round;

/// The average leaves out the seconds with less than this part of the mean.
const DENSITY_AVERAGE_FLOOR_DIVISOR: f64 = 4.0;

/// How the ends of long notes are judged.
#[derive(Clone, Copy, Debug, Deserialize, EnumString, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum LongNoteKind {
    Ln,
    Cn,
    Hcn,
}

/// The notes of a chart in columns, ordered by time and then lane.
#[derive(Clone, Debug, Deserialize)]
pub struct ChartNotes {
    #[serde(deserialize_with = "deserialize_integers")]
    pub time_us: Vec<i64>,
    #[serde(deserialize_with = "deserialize_integers")]
    pub lane: Vec<u8>,
    #[serde(deserialize_with = "deserialize_integers")]
    pub kind: Vec<u8>,
}

/// The layout of a chart as an administrator uploads it, checked before it comes here.
#[derive(Clone, Debug, Deserialize)]
pub struct ChartPattern {
    pub md5: String,
    pub sha256: String,
    /// Nothing when the chart does not say, which means `ln`.
    pub declared_ln: Option<LongNoteKind>,
    pub init_bpm: f64,
    pub notes: ChartNotes,
    pub tempo: Vec<TempoPoint>,
}

impl ChartPattern {
    pub fn has_judged_long_ends(&self) -> bool {
        matches!(self.declared_ln, Some(LongNoteKind::Cn | LongNoteKind::Hcn))
    }

    pub fn to_pattern(&self) -> Pattern {
        let long_end = if self.has_judged_long_ends() {
            NoteKind::ChargeEnd
        } else {
            NoteKind::LongEnd
        };
        let ChartNotes { time_us, lane, kind } = &self.notes;
        let notes = time_us.iter().zip(lane).zip(kind).map(|((time_us, lane), kind)| Note {
            time_us: *time_us,
            lane: *lane,
            kind: match kind {
                0 => NoteKind::Normal,
                1 => NoteKind::LongHead,
                2 => long_end,
                _ => NoteKind::Mine,
            },
        });
        Pattern {
            notes: notes.collect(),
            tempo: self.tempo.clone(),
            init_bpm: self.init_bpm,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct TagShare {
    pub notes: i64,
    pub ratio: f64,
}

/// Judged notes per second.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct ChartDensity {
    pub peak: i64,
    pub average: f64,
    pub late_average: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct BpmRange {
    pub min: f64,
    pub max: f64,
    pub max_to_min: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct ChartSoflan {
    pub tempo_jumps: i64,
    pub long_stops: i64,
    pub bpm: BpmRange,
}

/// The density around the judged notes of a chart, over two and eight seconds.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct ChartNps {
    pub p50_2s: f64,
    pub p90_2s: f64,
    pub max_2s: f64,
    pub max_8s: f64,
    /// How many seconds the density is sustained.
    pub sustained_s: f64,
}

/// What a chart is made of, on its own layout.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChartFeatures {
    pub analysis_version: i64,
    pub layout: Layout,
    pub layout_dependent_tags: [PatternTag; LAYOUT_DEPENDENT_TAGS.len()],
    pub judged_notes: i64,
    pub ln_end_judged: bool,
    pub length_ms: i64,
    pub tags: Record<PatternTag, TagShare>,
    pub density: ChartDensity,
    pub soflan: ChartSoflan,
    pub ln_ratio: f64,
    pub scratch_ratio: f64,
    pub mines: i64,
    pub nps: ChartNps,
    pub combos: Record<Combo, f64>,
    pub bpm_main_band: BpmBand,
}

fn ratio_of(part: i64, whole: i64) -> f64 {
    if whole > 0 { round_ratio(float(part) / float(whole)) } else { 0.0 }
}

fn density_of(notes: &[Note]) -> ChartDensity {
    let counts = density_window_counts(notes);
    let average = |counts: &[i64]| ratio_of(counts.iter().sum(), count(counts.len()));
    let mean = float(counts.iter().sum()) / float(count(counts.len()).max(1));
    let floor = whole((mean / DENSITY_AVERAGE_FLOOR_DIVISOR).floor());
    let counted: Vec<_> = counts.iter().copied().filter(|notes| *notes >= floor).collect();
    ChartDensity {
        peak: counts.iter().copied().max().unwrap_or_default(),
        average: average(&counted),
        // The last third of the seconds.
        late_average: average(&counts[counts.len() * 2 / 3..]),
    }
}

fn bpm_range(pattern: &Pattern) -> BpmRange {
    let positive = || {
        std::iter::once(pattern.init_bpm)
            .chain(pattern.tempo.iter().map(|point| point.bpm))
            .filter(|bpm| *bpm > 0.0)
    };
    let Some((min, max)) = positive().reduce(f64::min).zip(positive().reduce(f64::max)) else {
        return BpmRange {
            min: 0.0,
            max: 0.0,
            max_to_min: 0.0,
        };
    };
    BpmRange {
        min: round_ratio(min),
        max: round_ratio(max),
        max_to_min: round_ratio(max / min),
    }
}

fn nps_of(notes: &[Note]) -> ChartNps {
    let judged: Vec<_> = notes
        .iter()
        .zip(local_densities(notes))
        .filter(|(note, _)| note.kind.is_judged())
        .collect();
    let mut local: Vec<_> = judged.iter().map(|(_, density)| density.nps2).collect();
    local.sort_by(ascending);
    let mut sustained: Vec<_> = judged
        .iter()
        .filter(|(_, density)| density.context == DensityContext::Sustained)
        .map(|(note, _)| note.time_us)
        .collect();
    sustained.sort_unstable();
    let sustained_us = sustained
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .filter(|gap| *gap <= SUSTAIN_GAP_MAX_US)
        .sum();
    let round_nps = |nps| round_to_decimals(nps, PEAK_NPS_DECIMALS);
    ChartNps {
        p50_2s: round_nps(nearest_rank(&local, CHART_NPS_MEDIAN)),
        p90_2s: round_nps(nearest_rank(&local, CHART_NPS_HIGH)),
        max_2s: round_nps(local.last().copied().unwrap_or_default()),
        max_8s: round_nps(judged.iter().map(|(_, density)| density.nps8).fold(0.0, f64::max)),
        sustained_s: round_to_decimals(float(sustained_us) / MICROS_PER_SECOND, NPS_SUMMARY_DECIMALS),
    }
}

/// The most frequent pairs of tags with their shares.
fn combos_of_chart(tags: &[TagSet]) -> Record<Combo, f64> {
    let mut counts: BTreeMap<Combo, i64> = BTreeMap::new();
    for combo in tags.iter().flat_map(|tags| combos_of(*tags)) {
        *counts.entry(combo).or_default() += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|(_, notes)| -notes);
    counts
        .into_iter()
        .take(CHART_COMBO_TOP)
        .map(|(combo, notes)| (combo, ratio_of(notes, count(tags.len()))))
        .collect()
}

/// The band that most judged notes are in, the lowest between equals.
fn main_band(pattern: &Pattern) -> BpmBand {
    let lookup = TempoLookup::new(pattern);
    let mut counts = [0; BpmBand::VARIANTS.len()];
    for note in pattern.notes.iter().filter(|note| note.kind.is_judged()) {
        counts[BpmBand::of(lookup.bpm_at(note.time_us)) as usize] += 1;
    }
    let most = counts.iter().copied().max().unwrap_or_default();
    if most == 0 {
        return BpmBand::of(lookup.bpm_at(0));
    }
    let at = counts.iter().position(|notes| *notes == most).unwrap_or_default();
    BpmBand::VARIANTS[at]
}

/// Works out what is stored with the pattern of a chart.
pub fn compute_chart_features(chart: &ChartPattern) -> ChartFeatures {
    let pattern = chart.to_pattern();
    let notes = &pattern.notes;
    let tags: Vec<TagSet> = notes
        .iter()
        .zip(classify_pattern(&pattern))
        .filter(|(note, _)| note.kind.is_judged())
        .map(|(_, tags)| tags)
        .collect();
    let judged = count(tags.len());
    let counts: TagCounts = tags.iter().copied().collect();
    let count_of = |is_counted: &dyn Fn(&Note) -> bool| count(notes.iter().filter(|note| is_counted(note)).count());
    let onsets = count_of(&|note| note.kind.is_onset());
    let last_us = notes.iter().map(|note| note.time_us).max().unwrap_or_default();
    let (tempo_jumps, long_stops) = count_soflan_events(&pattern);
    ChartFeatures {
        analysis_version: ANALYSIS_VERSION,
        layout: Layout::Original,
        layout_dependent_tags: LAYOUT_DEPENDENT_TAGS,
        judged_notes: judged,
        ln_end_judged: chart.has_judged_long_ends(),
        length_ms: whole(round(float(last_us) / float(MICROS_PER_MILLI))),
        tags: PatternTag::VARIANTS
            .iter()
            .map(|tag| {
                let notes = counts.get(*tag);
                let ratio = ratio_of(notes, judged);
                (*tag, TagShare { notes, ratio })
            })
            .collect(),
        density: density_of(notes),
        soflan: ChartSoflan {
            tempo_jumps,
            long_stops,
            bpm: bpm_range(&pattern),
        },
        ln_ratio: ratio_of(count_of(&|note| note.kind == NoteKind::LongHead), onsets),
        scratch_ratio: ratio_of(count_of(&|note| note.kind.is_onset() && note.lane == SCRATCH_LANE), onsets),
        mines: count_of(&|note| note.kind == NoteKind::Mine),
        nps: nps_of(notes),
        combos: combos_of_chart(&tags),
        bpm_main_band: main_band(&pattern),
    }
}

/// The features that the first version did not have.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ChartFeatureExtras {
    pub nps: ChartNps,
    pub combos: Record<String, f64>,
    pub bpm_main_band: BpmBand,
}

/// Reads them from stored features of any version.
pub fn read_chart_feature_extras(features: &Value) -> Option<ChartFeatureExtras> {
    ChartFeatureExtras::deserialize(features).ok()
}
