use serde::{Deserialize, Serialize};

use super::{
    pattern_tags::PatternTag,
    weakness_key::{DensityPart, WeaknessKey},
};

/// What a part of a training chart is made of.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainingKind {
    Stream,
    ChordStream,
    Trill,
    Stair,
    Jack,
    ChordJack,
    ScratchSolo,
    ScratchMixed,
    ScratchRun,
    LnHold,
    LnRelease,
    Burst,
    Rest,
}

fn kinds_of_tag(tag: PatternTag) -> &'static [TrainingKind] {
    match tag {
        PatternTag::Chord2 | PatternTag::Chord3 | PatternTag::Chord4Plus => &[TrainingKind::ChordStream, TrainingKind::ChordJack],
        PatternTag::Jack => &[TrainingKind::Jack, TrainingKind::ChordJack],
        PatternTag::Trill => &[TrainingKind::Trill],
        PatternTag::Stair => &[TrainingKind::Stair],
        // Training charts have no mines.
        PatternTag::Stream | PatternTag::MineNear => &[TrainingKind::Stream],
        PatternTag::ScratchSolo => &[TrainingKind::ScratchSolo],
        PatternTag::ScratchChord | PatternTag::ScratchMixed | PatternTag::WithScratch => &[TrainingKind::ScratchMixed],
        PatternTag::ScratchRun => &[TrainingKind::ScratchRun],
        PatternTag::LnHead | PatternTag::LnEnd | PatternTag::LnHoldHit => &[TrainingKind::LnHold],
        PatternTag::LnReleaseThenHit => &[TrainingKind::LnRelease],
        PatternTag::Soflan => &[TrainingKind::Stream, TrainingKind::ChordStream],
        PatternTag::Dense => &[TrainingKind::Burst, TrainingKind::ChordStream],
    }
}

/// What trains a weakness, the best first.
pub fn training_kinds(key: WeaknessKey) -> Vec<TrainingKind> {
    match key {
        WeaknessKey::Tag(tag)
        | WeaknessKey::Solo(tag)
        | WeaknessKey::Timing(tag)
        | WeaknessKey::BpContext(tag)
        | WeaknessKey::GaugeContext(tag) => kinds_of_tag(tag).to_vec(),
        WeaknessKey::Combo(combo) => {
            let mut kinds = kinds_of_tag(combo.first).to_vec();
            for kind in kinds_of_tag(combo.second) {
                if !kinds.contains(kind) {
                    kinds.push(*kind);
                }
            }
            kinds
        }
        WeaknessKey::Lane(_) | WeaknessKey::Hand(_) => vec![TrainingKind::Stream, TrainingKind::Trill, TrainingKind::ChordStream],
        WeaknessKey::Bpm(_) | WeaknessKey::Soflan(_) | WeaknessKey::Density(DensityPart::Limit) => {
            vec![TrainingKind::Stream, TrainingKind::ChordStream]
        }
        WeaknessKey::Density(DensityPart::Sustained) => vec![TrainingKind::ChordStream, TrainingKind::Stream],
        WeaknessKey::Fatigue => vec![TrainingKind::ChordStream, TrainingKind::Burst],
    }
}
