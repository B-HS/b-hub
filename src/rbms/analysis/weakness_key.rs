use std::{fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use strum::{EnumString, IntoStaticStr};

use super::{
    constants::{BpmBand, Hand, LANE_NAMES, SCRATCH_LANE},
    pattern_tags::PatternTag,
    tag_combos::{COMBO_TAGS, Combo},
};

/// The part after a tempo change that is compared with the one before it.
#[derive(Clone, Copy, Debug, EnumString, Eq, Hash, IntoStaticStr, PartialEq)]
#[strum(serialize_all = "snake_case")]
pub enum SoflanPart {
    After,
    Settled,
}

#[derive(Clone, Copy, Debug, EnumString, Eq, Hash, IntoStaticStr, PartialEq)]
#[strum(serialize_all = "snake_case")]
pub enum DensityPart {
    /// The density that the player can keep up with.
    Limit,
    /// Sustained density against short bursts.
    Sustained,
}

/// What a weakness is about. Features hand it around as text, such as `combo:trill+dense`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum WeaknessKey {
    Tag(PatternTag),
    /// A tag without the others that are counted in pairs.
    Solo(PatternTag),
    Combo(Combo),
    Lane(u8),
    Hand(Hand),
    Timing(PatternTag),
    Bpm(BpmBand),
    Soflan(SoflanPart),
    Fatigue,
    Density(DensityPart),
    /// What comes before runs of missed notes.
    BpContext(PatternTag),
    /// What comes where the gauge falls.
    GaugeContext(PatternTag),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, IntoStaticStr, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum WeaknessKind {
    Tag,
    Solo,
    Combo,
    Lane,
    Hand,
    Timing,
    Bpm,
    Soflan,
    Fatigue,
    Density,
    BpContext,
    GaugeContext,
}

impl WeaknessKind {
    /// Whether charts can be picked for it by what they are made of.
    pub fn is_folder_selectable(self) -> bool {
        matches!(
            self,
            Self::Tag | Self::Solo | Self::Combo | Self::Density | Self::Bpm | Self::Soflan
        )
    }

    pub fn is_context(self) -> bool {
        matches!(self, Self::BpContext | Self::GaugeContext)
    }
}

impl WeaknessKey {
    pub fn kind(self) -> WeaknessKind {
        match self {
            Self::Tag(_) => WeaknessKind::Tag,
            Self::Solo(_) => WeaknessKind::Solo,
            Self::Combo(_) => WeaknessKind::Combo,
            Self::Lane(_) => WeaknessKind::Lane,
            Self::Hand(_) => WeaknessKind::Hand,
            Self::Timing(_) => WeaknessKind::Timing,
            Self::Bpm(_) => WeaknessKind::Bpm,
            Self::Soflan(_) => WeaknessKind::Soflan,
            Self::Fatigue => WeaknessKind::Fatigue,
            Self::Density(_) => WeaknessKind::Density,
            Self::BpContext(_) => WeaknessKind::BpContext,
            Self::GaugeContext(_) => WeaknessKind::GaugeContext,
        }
    }

    pub fn tags(self) -> Vec<PatternTag> {
        match self {
            Self::Tag(tag) | Self::Solo(tag) | Self::Timing(tag) | Self::BpContext(tag) | Self::GaugeContext(tag) => vec![tag],
            Self::Combo(Combo { first, second }) => vec![first, second],
            _ => Vec::new(),
        }
    }

    /// What follows the kind in the text, unless it is a tag or a pair.
    pub fn argument(self) -> Option<&'static str> {
        match self {
            Self::Lane(lane) => LANE_NAMES.get(usize::from(lane)).copied(),
            Self::Hand(hand) => Some(hand.into()),
            Self::Bpm(band) => Some(band.into()),
            Self::Soflan(part) => Some(part.into()),
            Self::Density(part) => Some(part.into()),
            _ => None,
        }
    }

    /// Whether plays in which the game played the scratch say nothing about it.
    pub fn is_scratch(self) -> bool {
        matches!(self, Self::Lane(SCRATCH_LANE) | Self::Hand(Hand::Scratch)) || self.tags().into_iter().any(PatternTag::is_scratch)
    }
}

impl fmt::Display for WeaknessKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind: &str = self.kind().into();
        match self {
            Self::Tag(tag) | Self::Solo(tag) | Self::Timing(tag) | Self::BpContext(tag) | Self::GaugeContext(tag) => {
                let tag: &str = tag.into();
                write!(formatter, "{kind}:{tag}")
            }
            Self::Combo(combo) => write!(formatter, "{kind}:{combo}"),
            Self::Fatigue => formatter.write_str(kind),
            _ => write!(formatter, "{kind}:{}", self.argument().unwrap_or_default()),
        }
    }
}

/// A text that names no weakness.
#[derive(Debug, thiserror::Error)]
#[error("not a weakness key")]
pub struct UnknownWeakness;

impl FromStr for WeaknessKey {
    type Err = UnknownWeakness;

    fn from_str(text: &str) -> Result<Self, UnknownWeakness> {
        let Some((kind, argument)) = text.split_once(':') else {
            return if text == "fatigue" {
                Ok(Self::Fatigue)
            } else {
                Err(UnknownWeakness)
            };
        };
        let tag = || argument.parse().ok();
        let key = match kind {
            "tag" => tag().map(Self::Tag),
            "timing" => tag().map(Self::Timing),
            "bp_context" => tag().map(Self::BpContext),
            "gauge_context" => tag().map(Self::GaugeContext),
            "solo" => tag().filter(|tag| COMBO_TAGS.contains(tag)).map(Self::Solo),
            "combo" => argument.parse().ok().map(Self::Combo),
            "lane" => (0..)
                .zip(LANE_NAMES)
                .find(|(_, name)| *name == argument)
                .map(|(lane, _)| Self::Lane(lane)),
            "hand" => argument.parse().ok().map(Self::Hand),
            "bpm" => argument.parse().ok().map(Self::Bpm),
            "soflan" => argument.parse().ok().map(Self::Soflan),
            "density" => argument.parse().ok().map(Self::Density),
            _ => None,
        };
        key.ok_or(UnknownWeakness)
    }
}

impl Serialize for WeaknessKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for WeaknessKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}
