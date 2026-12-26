use serde::{Deserialize, Serialize};
use strum::IntoStaticStr;

/// The patterns that a section can be laid with.
#[derive(Clone, Copy, Debug, Deserialize, Eq, IntoStaticStr, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum PatternKind {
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

impl PatternKind {
    pub fn lays_chords(self) -> bool {
        matches!(self, Self::ChordStream | Self::ChordJack)
    }

    pub fn lays_scratches(self) -> bool {
        matches!(self, Self::ScratchSolo | Self::ScratchMixed | Self::ScratchRun)
    }

    pub fn lays_long_notes(self) -> bool {
        matches!(self, Self::LnHold | Self::LnRelease)
    }

    /// Tells whether rows of one note gain keys where the density asks for more than a row on every cell.
    pub fn gains_chords(self) -> bool {
        matches!(
            self,
            Self::Stream | Self::Trill | Self::Stair | Self::Jack | Self::Burst | Self::ScratchSolo | Self::ScratchRun
        )
    }

    /// How many cells a measure may have, the coarsest first. Kinds that lay runs need cells that are close to each other.
    pub fn grids(self) -> &'static [u32] {
        match self {
            Self::Rest => &[4],
            Self::LnRelease => &[4, 8, 12, 16],
            Self::Stream | Self::Trill | Self::Stair | Self::Jack | Self::ChordJack | Self::ScratchRun => &[16, 24, 32],
            Self::ChordStream | Self::ScratchSolo | Self::ScratchMixed | Self::LnHold | Self::Burst => &[4, 8, 12, 16, 24, 32],
        }
    }
}

const CHORDS: &[PatternKind] = &[PatternKind::ChordStream, PatternKind::ChordJack];
const JACKS: &[PatternKind] = &[PatternKind::Jack, PatternKind::ChordJack];
const HANDS: &[PatternKind] = &[PatternKind::Stream, PatternKind::Trill, PatternKind::ChordStream];
const STREAMS: &[PatternKind] = &[PatternKind::Stream, PatternKind::ChordStream];
const EDGES: &[PatternKind] = &[PatternKind::Rest, PatternKind::Stream];

fn of_tag(tag: &str) -> &'static [PatternKind] {
    match tag {
        "chord_2" | "chord_3" | "chord_4plus" => CHORDS,
        "jack" => JACKS,
        "trill" => &[PatternKind::Trill],
        "stair" => &[PatternKind::Stair],
        "stream" | "mine_near" => &[PatternKind::Stream],
        "scratch_solo" => &[PatternKind::ScratchSolo],
        "scratch_chord" | "scratch_mixed" | "with_scratch" => &[PatternKind::ScratchMixed],
        "scratch_run" => &[PatternKind::ScratchRun],
        "ln_head" | "ln_end" | "ln_hold_hit" => &[PatternKind::LnHold],
        "ln_release_then_hit" => &[PatternKind::LnRelease],
        "soflan" => STREAMS,
        "dense" => &[PatternKind::Burst, PatternKind::ChordStream],
        _ => &[],
    }
}

/// Lists what trains a weakness. A section of any other kind becomes one of the first.
pub fn kinds_of_key(key: &str) -> Vec<PatternKind> {
    let kinds = match key {
        "fatigue" => &[PatternKind::ChordStream, PatternKind::Burst],
        "density:limit" => STREAMS,
        "density:sustained" => &[PatternKind::ChordStream, PatternKind::Stream],
        "warmup" | "cooldown" => EDGES,
        _ => match key.split_once(':') {
            Some(("tag" | "solo" | "timing" | "bp_context" | "gauge_context", tag)) => of_tag(tag),
            Some(("lane" | "hand", _)) => HANDS,
            Some(("bpm" | "soflan", _)) => STREAMS,
            Some(("combo", tags)) => return of_combo(tags),
            _ => &[],
        },
    };
    kinds.to_vec()
}

fn of_combo(tags: &str) -> Vec<PatternKind> {
    let lists: Vec<_> = tags.split('+').map(of_tag).collect();
    let [first, second] = lists[..] else { return Vec::new() };
    if first.is_empty() || second.is_empty() {
        return Vec::new();
    }
    let others = second.iter().filter(|kind| !first.contains(kind));
    first.iter().chain(others).copied().collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::golden;

    #[test]
    fn trains_keys_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/training-kinds.json")) {
            assert_eq!(json!(kinds_of_key(input.as_str().unwrap())), output, "{input}");
        }
    }
}
