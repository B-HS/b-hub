use serde::{Deserialize, Serialize};

use super::{
    kind::{PatternKind, kinds_of_key},
    spec::{
        Correction, CorrectionField, CorrectionValue, Intensity, LaneHint, MAX_NPS, MIN_NPS, PlanBounds, SectionPlan, Shape, WARMUP_KEY,
        round_nps,
    },
    timing::{CHART_US, TAIL_US, measure_us},
};
use crate::javascript::number::round;

pub const MIN_SECTIONS: usize = 3;
pub const MAX_SECTIONS: usize = 12;
const MIN_BPM: u32 = 100;
const MAX_BPM: u32 = 220;
/// With this, a minute is a whole number of measures.
const BPM_STEP: u32 = 4;
const BPM_RATIOS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
const NEUTRAL_RATIO: usize = 2;
const MIN_SECTION_BPM: f64 = 60.0;
const MAX_SECTION_BPM: f64 = 300.0;
const MIN_WEIGHT: f64 = 1.0;
const MAX_WEIGHT: f64 = 10.0;
const MIN_MEASURES: u32 = 1;
const FIRST_NOTE_MEASURE: u32 = 1;
const MIN_CHORD_SIZE: u32 = 2;
const MAX_CHORD_SIZE: u32 = 4;
const MAX_MIX_RATIO: f64 = 0.5;
const DEFAULT_LIMIT_NPS: f64 = 12.0;
const WARMUP_MAX_SHARE: f64 = 0.08;
/// How much denser the densest part of a chart is than its 90th percentile.
const PEAK_OVER_P90: f64 = 1.25;
const MICROS_PER_SECOND: f64 = 1_000_000.0;

/// What a provider answers when it is asked for a chart.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Plan {
    pub description: String,
    pub base_bpm: f64,
    /// Where in the range of the intensity the chart lies, from 0 to 1.
    pub level: f64,
    pub shape: Shape,
    pub sections: Vec<PlannedSection>,
    pub advice: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlannedSection {
    pub focus_key: String,
    pub kind: PatternKind,
    pub weight: f64,
    pub lane_hint: LaneHint,
    pub chord_size: f64,
    pub scratch_ratio: f64,
    pub ln_ratio: f64,
    pub bpm_ratio: f64,
    pub intent: String,
}

/// What the profile of a player says about density.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct PlayerDensity {
    pub limit_nps_ex: Option<f64>,
    pub max_seen_nps: Option<f64>,
}

/// The ranges that a plan is held to.
#[derive(Clone, Debug, Serialize)]
pub struct Bounds {
    pub limit_nps: f64,
    pub p90_min: f64,
    pub p90_max: f64,
    pub bpm_min: u32,
    pub bpm_max: u32,
    pub sections_min: usize,
    pub sections_max: usize,
    pub length_s: f64,
    pub warmup_max_s: f64,
}

impl Bounds {
    pub fn new(density: PlayerDensity, intensity: Intensity) -> Self {
        let within = |nps: f64| round_nps(nps.clamp(MIN_NPS, MAX_NPS));
        let limit = density.limit_nps_ex.or(density.max_seen_nps).unwrap_or(DEFAULT_LIMIT_NPS);
        let (lowest, highest) = match intensity {
            Intensity::Build => (0.9, 1.0),
            Intensity::Push => (1.0, 1.1),
            Intensity::Over => (1.15, 1.3),
        };
        let p90_min = within(limit * lowest);
        Self {
            limit_nps: within(limit),
            p90_min,
            p90_max: p90_min.max(within(limit * highest)),
            bpm_min: MIN_BPM,
            bpm_max: MAX_BPM,
            sections_min: MIN_SECTIONS,
            sections_max: MAX_SECTIONS,
            length_s: CHART_US / MICROS_PER_SECOND,
            warmup_max_s: (CHART_US * WARMUP_MAX_SHARE) / MICROS_PER_SECOND,
        }
    }
}

/// The part of a plan that decides which chart comes out. The names and values are part of the seed.
#[derive(Clone, Debug, Serialize)]
pub struct Layout {
    pub base_bpm: u32,
    pub sections: Vec<SectionPlan>,
    pub bounds: PlanBounds,
}

#[derive(Clone, Debug)]
pub struct CorrectedPlan {
    pub layout: Layout,
    pub corrections: Vec<Correction>,
}

/// Why a plan makes no chart.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum UnusablePlan {
    /// The plan has more sections than a provider may answer with, whether they can be used or not.
    #[error("the plan has {0} sections, which is too many")]
    TooManySections(usize),
    /// Fewer sections than a chart needs name a weakness that may be trained.
    #[error("only {0} sections of the plan can be used")]
    TooFewSections(usize),
}

#[derive(Default)]
struct Corrections(Vec<Correction>);

impl Corrections {
    fn record(&mut self, section: Option<u32>, field: CorrectionField, from: impl Into<CorrectionValue>, to: impl Into<CorrectionValue>) {
        let (from, to) = (from.into(), to.into());
        if from != to {
            self.0.push(Correction {
                section,
                field,
                from: Some(from),
                to: Some(to),
            });
        }
    }
}

/// A section with its number in the plan.
type Kept<'a> = (u32, &'a PlannedSection);

/// Turns the plan of a provider into one that can be laid out, and lists what had to change. Sections that train nothing allowed are
/// left out, and so is a warm-up that does not come first. The tempo rises until the finest grid can carry the densest part.
pub fn correct(plan: &Plan, allowed_keys: &[&str], bounds: &Bounds) -> Result<CorrectedPlan, UnusablePlan> {
    if plan.sections.len() > MAX_SECTIONS {
        return Err(UnusablePlan::TooManySections(plan.sections.len()));
    }
    let mut corrections = Corrections::default();
    let mut kept: Vec<Kept<'_>> = Vec::new();
    for (original, section) in (0..).zip(&plan.sections) {
        let is_late_warmup = section.focus_key == WARMUP_KEY && !kept.is_empty();
        if allowed_keys.contains(&section.focus_key.as_str()) && !is_late_warmup {
            kept.push((original, section));
        } else {
            corrections.0.push(Correction {
                section: Some(original),
                field: CorrectionField::FocusKey,
                from: Some(CorrectionValue::Text(section.focus_key.clone())),
                to: None,
            });
        }
    }
    if kept.len() < MIN_SECTIONS {
        return Err(UnusablePlan::TooFewSections(kept.len()));
    }

    let level = plan.level.clamp(0.0, 1.0);
    corrections.record(None, CorrectionField::Level, plan.level, level);
    let p90_target = round_nps(bounds.p90_min + level * (bounds.p90_max - bounds.p90_min));
    let base_bpm = find_base_bpm(plan.base_bpm, &kept, p90_target * PEAK_OVER_P90);
    corrections.record(None, CorrectionField::BaseBpm, plan.base_bpm, f64::from(base_bpm));

    let mut shaped: Vec<_> = kept.iter().map(|(_, section)| shape_section(section, base_bpm)).collect();
    for ((original, section), shaped) in kept.iter().zip(&shaped) {
        let SectionPlan {
            chord_size,
            scratch_ratio,
            ln_ratio,
            ..
        } = shaped.plan;
        let numbers = [
            (CorrectionField::BpmRatio, section.bpm_ratio, shaped.bpm_ratio),
            (CorrectionField::Weight, section.weight, shaped.weight),
            (CorrectionField::ChordSize, section.chord_size, f64::from(chord_size)),
            (CorrectionField::ScratchRatio, section.scratch_ratio, scratch_ratio),
            (CorrectionField::LnRatio, section.ln_ratio, ln_ratio),
        ];
        corrections.record(Some(*original), CorrectionField::Kind, section.kind, shaped.plan.kind);
        for (field, from, to) in numbers {
            corrections.record(Some(*original), field, from, to);
        }
    }

    let measures = distribute_measures(&shaped, base_bpm);
    let mut measure_from = FIRST_NOTE_MEASURE;
    for (((index, shaped), (original, _)), (wanted, count)) in (0..).zip(&mut shaped).zip(&kept).zip(measures) {
        corrections.record(Some(*original), CorrectionField::Measures, f64::from(wanted), f64::from(count));
        shaped.plan.index = index;
        shaped.plan.measure_from = measure_from;
        shaped.plan.measure_count = count;
        measure_from += count;
    }
    Ok(CorrectedPlan {
        layout: Layout {
            base_bpm,
            sections: shaped.into_iter().map(|shaped| shaped.plan).collect(),
            bounds: PlanBounds {
                limit_nps: bounds.limit_nps,
                p90_min: bounds.p90_min,
                p90_max: bounds.p90_max,
                level,
                p90_target,
                shape: plan.shape,
            },
        },
        corrections: corrections.0,
    })
}

/// Finds the first tempo from the wanted one on at which every section but the warm-up can be as dense as the peak.
fn find_base_bpm(wanted: f64, kept: &[Kept<'_>], peak_nps: f64) -> u32 {
    let steps = round(wanted.clamp(f64::from(MIN_BPM), f64::from(MAX_BPM)) / f64::from(BPM_STEP));
    let first = steps as u32 * BPM_STEP;
    let fits = |bpm: &u32| {
        kept.iter()
            .map(|(_, section)| shape_section(section, *bpm).plan)
            .all(|plan| plan.is_warmup() || plan.max_nps() >= peak_nps)
    };
    (first..=MAX_BPM).step_by(BPM_STEP as usize).find(fits).unwrap_or(MAX_BPM)
}

/// Finds the ratio nearest to the wanted one, and goes toward the base tempo while the section would be too slow or too fast.
fn correct_bpm_ratio(wanted: f64, base_bpm: f64) -> f64 {
    let distance = |at: usize| (BPM_RATIOS[at] - wanted).abs();
    let mut at = (1..BPM_RATIOS.len()).fold(0, |best, at| if distance(at) < distance(best) { at } else { best });
    let is_within = |at: usize| (MIN_SECTION_BPM..=MAX_SECTION_BPM).contains(&(base_bpm * BPM_RATIOS[at]));
    while at != NEUTRAL_RATIO && !is_within(at) {
        at = if at < NEUTRAL_RATIO { at + 1 } else { at - 1 };
    }
    BPM_RATIOS[at]
}

struct ShapedSection {
    weight: f64,
    bpm_ratio: f64,
    /// Has no place yet.
    plan: SectionPlan,
}

/// Holds the values of a section to their ranges and makes it a kind that trains its key.
fn shape_section(section: &PlannedSection, base_bpm: u32) -> ShapedSection {
    let kinds = kinds_of_key(&section.focus_key);
    let kind = if kinds.is_empty() || kinds.contains(&section.kind) {
        section.kind
    } else {
        kinds[0]
    };
    let bpm_ratio = correct_bpm_ratio(section.bpm_ratio, f64::from(base_bpm));
    let mix_ratio = |ratio: f64, is_part_of_kind: bool| if is_part_of_kind { 0.0 } else { ratio.clamp(0.0, MAX_MIX_RATIO) };
    let chord_size = round(section.chord_size).clamp(f64::from(MIN_CHORD_SIZE), f64::from(MAX_CHORD_SIZE));
    ShapedSection {
        weight: section.weight.clamp(MIN_WEIGHT, MAX_WEIGHT),
        bpm_ratio,
        plan: SectionPlan {
            index: 0,
            focus_key: section.focus_key.clone(),
            kind,
            lane_hint: section.lane_hint,
            chord_size: if kind.lays_chords() { chord_size as u32 } else { 1 },
            scratch_ratio: mix_ratio(section.scratch_ratio, kind.lays_scratches()),
            ln_ratio: mix_ratio(section.ln_ratio, kind.lays_long_notes()),
            bpm: f64::from(base_bpm) * bpm_ratio,
            measure_from: 0,
            measure_count: 0,
            intent: section.intent.clone(),
        },
    }
}

/// The most measures that a section may take. Only the warm-up is limited.
fn max_measures(section: &SectionPlan) -> u32 {
    if section.is_warmup() {
        (((CHART_US * WARMUP_MAX_SHARE) / measure_us(section.bpm)).floor() as u32).max(MIN_MEASURES)
    } else {
        u32::MAX
    }
}

/// Shares the time between the count-in and the tail by weight. The longest sections lose measures while there are too many, and the
/// heaviest ones that fit gain some while there is room. Returns what the weights alone would give next to each result.
fn distribute_measures(sections: &[ShapedSection], base_bpm: u32) -> Vec<(u32, u32)> {
    let available = CHART_US - measure_us(f64::from(base_bpm)) - TAIL_US;
    let total_weight: f64 = sections.iter().map(|section| section.weight).sum();
    let lengths: Vec<_> = sections.iter().map(|section| measure_us(section.plan.bpm)).collect();
    let limits: Vec<_> = sections.iter().map(|section| max_measures(&section.plan)).collect();
    let wanted: Vec<_> = sections
        .iter()
        .zip(&lengths)
        .map(|(section, length)| (round((available * section.weight) / total_weight / length) as u32).max(MIN_MEASURES))
        .collect();
    let mut measures: Vec<_> = wanted.iter().zip(&limits).map(|(wanted, limit)| *wanted.min(limit)).collect();
    let total = |measures: &[u32]| -> f64 {
        measures
            .iter()
            .zip(&lengths)
            .map(|(count, length)| f64::from(*count) * length)
            .sum()
    };

    while total(&measures) > available {
        let longest = measures
            .iter_mut()
            .filter(|count| **count > MIN_MEASURES)
            .max_by_key(|count| **count);
        let Some(longest) = longest else { break };
        *longest -= 1;
    }
    let mut by_weight: Vec<_> = (0..sections.len()).collect();
    by_weight.sort_by(|left, right| sections[*right].weight.total_cmp(&sections[*left].weight));
    loop {
        let fitting = by_weight.iter().find(|index| {
            let mut grown = measures.clone();
            grown[**index] += 1;
            measures[**index] < limits[**index] && total(&grown) <= available
        });
        let Some(fitting) = fitting else { break };
        measures[*fitting] += 1;
    }
    wanted.into_iter().zip(measures).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{golden, javascript::json::to_string};

    fn plan(keys: &[&str]) -> Plan {
        let section = |key: &&str| {
            json!({
                "focus_key": key, "kind": "stream", "weight": 3, "lane_hint": "all", "chord_size": 2,
                "scratch_ratio": 0, "ln_ratio": 0, "bpm_ratio": 1, "intent": "",
            })
        };
        let sections: Vec<_> = keys.iter().map(section).collect();
        serde_json::from_value(json!({
            "description": "", "base_bpm": 150, "level": 0.5, "shape": "dip", "sections": sections, "advice": "",
        }))
        .unwrap()
    }

    #[test]
    fn refuses_plans_with_too_many_or_too_few_sections() {
        let density = PlayerDensity {
            limit_nps_ex: None,
            max_seen_nps: None,
        };
        let bounds = Bounds::new(density, Intensity::Push);
        let refusal = |keys: &[&str]| correct(&plan(keys), &["any"], &bounds).err();
        assert_eq!(refusal(&["any"; MAX_SECTIONS]), None);
        assert_eq!(refusal(&["any"; MAX_SECTIONS + 1]), Some(UnusablePlan::TooManySections(13)));
        assert_eq!(refusal(&["other"; MAX_SECTIONS + 1]), Some(UnusablePlan::TooManySections(13)));
        assert_eq!(refusal(&["any", "any", "other"]), Some(UnusablePlan::TooFewSections(2)));
        assert_eq!(refusal(&[]), Some(UnusablePlan::TooFewSections(0)));
    }

    #[test]
    fn has_the_bounds_of_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/training-bounds.json")) {
            let density = serde_json::from_value(input["density"].clone()).unwrap();
            let intensity = serde_json::from_value(input["intensity"].clone()).unwrap();
            assert_eq!(to_string(&json!(Bounds::new(density, intensity))), to_string(&output), "{input}");
        }
    }
}
