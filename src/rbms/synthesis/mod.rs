//! Makes the training charts. The same specification always gives the same bytes, so the arithmetic follows the original step by step,
//! down to the order in which numbers are added and drawn. A change to it needs a new [`GENERATOR_VERSION`].
//!
//! From [`correct`] to [`pack`], a chart can take several milliseconds. Requests do all of it in one [`crate::heavy::run`], in the
//! shared lane.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    reason = "a chart lasts a minute, so its numbers are small, and the original compares and cuts them in the same way"
)]

mod archive;
mod bms;
mod board;
mod curve;
mod kind;
mod layout;
mod pattern;
mod plan;
mod random;
mod section;
mod sound;
mod spec;
mod timing;

use std::collections::HashSet;

use crate::javascript::number::round;
use bms::Note;
use layout::{Chart, ChartLayout};
use spec::{Section, SpecBounds, round_nps};
use timing::{MEASURE_TICKS, position};

pub use archive::pack;
pub use bms::{WrittenChart, write_chart};
pub use kind::{PatternKind, kinds_of_key};
pub use pattern::{PatternDocument, PatternNotes, TempoPoint};
pub use plan::{Bounds, CorrectedPlan, Plan, PlannedSection, PlayerDensity, UnusablePlan, correct};
pub use spec::{
    Correction, CorrectionField, CorrectionValue, GENERATOR_VERSION, Intensity, LaneHint, NewChart, Shape, Spec, SpecInput, short_id,
};

/// How often a chart is laid at most, and how far from its target it may be to stop earlier.
const MAX_PASSES: usize = 3;
const TOLERANCE: f64 = 0.02;
/// How far the mean may move away from what the curve asks for.
const MAX_REFINEMENT: f64 = 1.25;
const MIN_PLAY_LEVEL: f64 = 1.0;
const MAX_PLAY_LEVEL: f64 = 60.0;
const MICROS_PER_SECOND: f64 = 1_000_000.0;

/// Lays the notes of a chart and fills in what came out. Several densities are tried until one is close to the target.
pub fn synthesize(input: SpecInput) -> (Spec, Vec<Note>) {
    let layout = ChartLayout::new(&input);
    let target = input.bounds.p90_target;
    let distance = |chart: &Chart| (chart.body_p90 - target).abs() / target;
    let lowest = layout.mean.value / MAX_REFINEMENT;
    let highest = layout.mean.max.min(layout.mean.value * MAX_REFINEMENT);
    let mut best = layout.lay(layout.mean.value);
    let (mut mean, mut body_p90) = (best.mean, best.body_p90);
    for _ in 1..MAX_PASSES {
        if distance(&best) <= TOLERANCE || body_p90 <= 0.0 {
            break;
        }
        let chart = layout.lay(((mean * target) / body_p90).max(lowest).min(highest));
        (mean, body_p90) = (chart.mean, chart.body_p90);
        if distance(&chart) < distance(&best) {
            best = chart;
        }
    }

    let originals = original_sections(&input);
    let mut corrections: Vec<_> = input
        .corrections
        .iter()
        .filter(|correction| correction.field != CorrectionField::ChordFill)
        .cloned()
        .collect();
    let mut sections = Vec::with_capacity(input.sections.len());
    for (index, plan) in input.sections.iter().enumerate() {
        let ticks = plan.start_tick()..plan.end_tick();
        let laid = best.board.notes.iter().filter(|note| ticks.contains(&note.tick));
        let (notes, rows) = laid.fold((0, HashSet::new()), |(notes, mut rows), note| {
            rows.insert(note.tick);
            (notes + 1, rows)
        });
        let rows = rows.len();
        let from_us = best.timeline.time_at(position(ticks.start));
        let to_us = best.timeline.time_at(position(ticks.end));
        let per_second = |count: usize| {
            if to_us > from_us {
                round_nps((count as f64 * MICROS_PER_SECOND) / (to_us - from_us) as f64)
            } else {
                0.0
            }
        };
        let targets: f64 = ticks.map(|tick| layout.density_at(best.mean, plan, tick)).sum();
        let (grid, chord_keys) = best.sections[index];
        let planned = round_nps(plan.notes_per_row());
        let notes_per_row = if rows > 0 { round_nps(notes as f64 / rows as f64) } else { planned };
        if chord_keys > 0 && notes_per_row != planned {
            corrections.push(Correction {
                section: originals.get(index).copied().or(Some(index as u32)),
                field: CorrectionField::ChordFill,
                from: Some(planned.into()),
                to: Some(notes_per_row.into()),
            });
        }
        sections.push(Section {
            target_nps: round_nps(targets / f64::from(plan.measure_count * MEASURE_TICKS)),
            from_us,
            to_us,
            grid,
            actual_nps: per_second(notes),
            actual_rps: Some(per_second(rows)),
            notes,
            plan: plan.clone(),
        });
    }
    let (mean, noise_seed) = (best.mean, layout.noise_seed);
    let spec = Spec {
        generator_version: input.generator_version,
        seed: input.seed,
        base_bpm: input.base_bpm,
        play_level: round(best.body_p90).clamp(MIN_PLAY_LEVEL, MAX_PLAY_LEVEL) as u32,
        bounds: Some(SpecBounds {
            plan: input.bounds.clone(),
            mean_nps: round_nps(mean),
            noise_seed,
        }),
        sections,
        corrections,
        title: input.title,
        subtitle: input.subtitle,
    };
    (spec, best.notes)
}

/// Finds the numbers that the sections had before some were left out.
fn original_sections(input: &SpecInput) -> Vec<u32> {
    let left_out: HashSet<_> = input
        .corrections
        .iter()
        .filter(|correction| correction.field == CorrectionField::FocusKey && correction.to.is_none())
        .filter_map(|correction| correction.section)
        .collect();
    let count = (input.sections.len() + left_out.len()) as u32;
    (0..count).filter(|original| !left_out.contains(original)).collect()
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::{golden, javascript::json::to_sorted_string};

    #[derive(Deserialize)]
    struct Contract {
        spec: Spec,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Request {
        id: String,
        user_id: String,
        created_at: i64,
        intensity: Intensity,
        density: PlayerDensity,
        plan: Plan,
    }

    const KEYS: [&str; 9] = [
        "any",
        "warmup",
        "tag:trill",
        "solo:scratch_run",
        "combo:ln_head+jack",
        "hand:left",
        "fatigue",
        "density:limit",
        "tag:chord_3",
    ];

    fn input_of(spec: &Spec) -> SpecInput {
        let spec = spec.clone();
        SpecInput {
            generator_version: spec.generator_version,
            seed: spec.seed,
            base_bpm: spec.base_bpm,
            title: spec.title,
            subtitle: spec.subtitle,
            bounds: spec.bounds.unwrap().plan,
            sections: spec.sections.into_iter().map(|section| section.plan).collect(),
            corrections: spec.corrections,
        }
    }

    /// The patterns are what the reader of the game made of the charts.
    #[test]
    fn writes_the_charts_that_the_game_was_tested_with() {
        macro_rules! contract {
            ($name:literal) => {
                (
                    include_str!(concat!("contract/", $name, ".spec.json")),
                    include_str!(concat!("contract/", $name, ".bms")),
                    include_str!(concat!("contract/", $name, ".pattern.json")),
                )
            };
        }
        for (spec, chart, pattern) in [contract!("basic-160"), contract!("soflan-ln"), contract!("scratch-mix")] {
            let expected: Value = serde_json::from_str(spec).unwrap();
            let Contract { spec } = serde_json::from_str(spec).unwrap();
            let (filled, notes) = synthesize(input_of(&spec));
            assert_eq!(filled, spec);
            assert_eq!(to_sorted_string(&json!(filled)), to_sorted_string(&expected["spec"]));

            let written = write_chart(&filled, &notes);
            assert_eq!(String::from_utf8(written.bytes.clone()).unwrap(), chart);
            let pattern: Value = serde_json::from_str(pattern).unwrap();
            assert_eq!(
                to_sorted_string(&json!(PatternDocument::new(&filled, &written))),
                to_sorted_string(&pattern)
            );
        }
    }

    #[test]
    fn makes_the_same_charts_from_plans_as_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/training-chart.json")) {
            let request: Request = serde_json::from_value(input.clone()).unwrap();
            let corrected = correct(&request.plan, &KEYS, &Bounds::new(request.density, request.intensity));
            let Ok(corrected) = corrected else {
                assert_eq!(output, Value::Null, "{input}");
                continue;
            };
            let chart = NewChart {
                id: &request.id,
                account_id: &request.user_id,
                created_at: request.created_at,
                intensity: request.intensity,
            };
            let (spec, notes) = synthesize(SpecInput::new(&chart, corrected));
            assert_eq!(to_sorted_string(&json!(spec)), to_sorted_string(&output["spec"]), "{input}");
            let written = write_chart(&spec, &notes);
            assert_eq!(written.md5, output["md5"], "{input}");
            assert_eq!(written.sha256, output["sha256"], "{input}");
            let pattern = to_sorted_string(&json!(PatternDocument::new(&spec, &written)));
            assert_eq!(hex::encode(Sha256::digest(pattern)), output["pattern_sha256"], "{input}");
        }
    }
}
