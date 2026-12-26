use std::{collections::BTreeMap, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

use super::{
    pattern_tags::{PatternTag, TagSet},
    play_cells::{CompactCell, Hit},
    record::Record,
};

/// The tags whose pairs are counted.
pub const COMBO_TAGS: [PatternTag; 15] = [
    PatternTag::Chord2,
    PatternTag::Chord3,
    PatternTag::Chord4Plus,
    PatternTag::Jack,
    PatternTag::Trill,
    PatternTag::Stair,
    PatternTag::Stream,
    PatternTag::ScratchChord,
    PatternTag::ScratchMixed,
    PatternTag::WithScratch,
    PatternTag::ScratchRun,
    PatternTag::LnHoldHit,
    PatternTag::LnReleaseThenHit,
    PatternTag::Soflan,
    PatternTag::Dense,
];

const SEPARATOR: char = '+';

/// Two tags of one note, the earlier one of the list first.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Combo {
    pub first: PatternTag,
    pub second: PatternTag,
}

impl Combo {
    pub fn all() -> impl Iterator<Item = Self> {
        pairs_of(&COMBO_TAGS)
    }
}

/// The name of a pair that is none.
#[derive(Debug, thiserror::Error)]
#[error("not a pair of tags")]
pub struct UnknownCombo;

impl FromStr for Combo {
    type Err = UnknownCombo;

    fn from_str(text: &str) -> Result<Self, UnknownCombo> {
        let (first, second) = text.split_once(SEPARATOR).ok_or(UnknownCombo)?;
        let [first, second] = [first, second].map(|tag| PatternTag::from_str(tag).ok().filter(|tag| COMBO_TAGS.contains(tag)));
        match (first, second) {
            (Some(first), Some(second)) if first < second => Ok(Self { first, second }),
            _ => Err(UnknownCombo),
        }
    }
}

impl std::fmt::Display for Combo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [first, second]: [&str; 2] = [self.first.into(), self.second.into()];
        write!(formatter, "{first}{SEPARATOR}{second}")
    }
}

impl Serialize for Combo {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Combo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

fn pairs_of(tags: &[PatternTag]) -> impl Iterator<Item = Combo> {
    tags.iter().enumerate().flat_map(|(at, first)| {
        tags[at + 1..].iter().map(|second| Combo {
            first: *first,
            second: *second,
        })
    })
}

pub fn combo_tags(tags: TagSet) -> Vec<PatternTag> {
    tags.iter().filter(|tag| COMBO_TAGS.contains(tag)).collect()
}

pub fn combos_of(tags: TagSet) -> Vec<Combo> {
    pairs_of(&combo_tags(tags)).collect()
}

/// The judgements of the notes with each pair of tags, and of those with only one of these tags.
pub fn compute_tag_combos(notes: impl IntoIterator<Item = (TagSet, Hit)>) -> (Record<Combo, CompactCell>, Record<PatternTag, CompactCell>) {
    let mut pairs: BTreeMap<Combo, CompactCell> = BTreeMap::new();
    let mut solos: BTreeMap<PatternTag, CompactCell> = BTreeMap::new();
    for (tags, hit) in notes {
        let tags = combo_tags(tags);
        if let [tag] = tags[..] {
            solos.entry(tag).or_default().add(hit);
        }
        for combo in pairs_of(&tags) {
            pairs.entry(combo).or_default().add(hit);
        }
    }
    (pairs.into_iter().collect(), solos.into_iter().collect())
}
