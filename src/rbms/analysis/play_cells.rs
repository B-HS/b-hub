use serde::{Deserialize, Serialize};
use strum::VariantArray;

use super::{
    constants::{MICROS_PER_MILLI, RATIO_DECIMALS},
    number::{float, round_to_decimals},
    pattern_tags::{PatternTag, TagSet},
    record::Record,
};
use crate::javascript::number::round;

pub const EX_PER_PGREAT: i64 = 2;

/// The judgements a note can take.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Grade {
    PGreat,
    Great,
    Good,
    Bad,
    Poor,
}

impl Grade {
    /// Reads what the client writes for a note. A note that took no judgement has none.
    pub fn from_state(state: u8) -> Option<Self> {
        match state {
            1 => Some(Self::PGreat),
            2 => Some(Self::Great),
            3 => Some(Self::Good),
            4 => Some(Self::Bad),
            5 => Some(Self::Poor),
            _ => None,
        }
    }

    pub fn ex_score(self) -> i64 {
        match self {
            Self::PGreat => EX_PER_PGREAT,
            Self::Great => 1,
            Self::Good | Self::Bad | Self::Poor => 0,
        }
    }

    pub fn is_break(self) -> bool {
        matches!(self, Self::Bad | Self::Poor)
    }

    /// Whether the player did well.
    pub fn is_clean(self) -> bool {
        matches!(self, Self::PGreat | Self::Great)
    }

    /// Whether the note counts as early or late.
    pub fn has_side(self) -> bool {
        matches!(self, Self::Great | Self::Good | Self::Bad)
    }
}

/// How a note was hit. The error is positive when it was early.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub grade: Grade,
    pub err_us: i64,
}

/// The judgements of some notes, in numbers that add up across plays.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct CompactCell {
    pub notes: i64,
    pub ex_score: i64,
    pub bp: i64,
    pub fast: i64,
    pub slow: i64,
}

impl CompactCell {
    pub fn add(&mut self, Hit { grade, err_us }: Hit) {
        self.notes += 1;
        self.ex_score += grade.ex_score();
        self.bp += i64::from(grade.is_break());
        if grade.has_side() {
            if err_us >= 0 {
                self.fast += 1;
            } else {
                self.slow += 1;
            }
        }
    }
}

/// The errors of the notes that were hit, in sums that add up across plays.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct TimingMoments {
    pub n: i64,
    pub sum_us: f64,
    pub sumsq_ms2: f64,
    pub fast_n: i64,
    pub fast_sum_us: f64,
    pub slow_n: i64,
    pub slow_sum_us: f64,
}

impl TimingMoments {
    pub fn add(&mut self, Hit { grade, err_us }: Hit) {
        if grade == Grade::Poor {
            return;
        }
        let err = float(err_us);
        let err_ms = err / float(MICROS_PER_MILLI);
        self.n += 1;
        self.sum_us += err;
        self.sumsq_ms2 += err_ms * err_ms;
        if err_us >= 0 {
            self.fast_n += 1;
            self.fast_sum_us += err;
        } else {
            self.slow_n += 1;
            self.slow_sum_us += err;
        }
    }

    /// The sums as they are stored.
    pub fn finish(self) -> Self {
        Self {
            sum_us: round(self.sum_us),
            sumsq_ms2: round_to_decimals(self.sumsq_ms2, RATIO_DECIMALS),
            fast_sum_us: round(self.fast_sum_us),
            slow_sum_us: round(self.slow_sum_us),
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Group {
    pub cell: CompactCell,
    pub moments: TimingMoments,
}

impl Group {
    pub fn add(&mut self, hit: Hit) {
        self.cell.add(hit);
        self.moments.add(hit);
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct TagNotes {
    pub tag: PatternTag,
    pub notes: i64,
}

/// How many notes have each tag.
#[derive(Clone, Copy, Debug, Default)]
pub struct TagCounts([i64; PatternTag::VARIANTS.len()]);

impl TagCounts {
    pub fn add(&mut self, tags: TagSet) {
        for tag in tags.iter() {
            self.0[tag as usize] += 1;
        }
    }

    /// What was added to earlier counts to get these.
    pub fn since(&self, earlier: &Self) -> Self {
        Self(std::array::from_fn(|at| self.0[at] - earlier.0[at]))
    }

    pub fn get(&self, tag: PatternTag) -> i64 {
        self.0[tag as usize]
    }

    fn present(&self) -> impl Iterator<Item = (PatternTag, i64)> {
        PatternTag::VARIANTS.iter().copied().zip(self.0).filter(|(_, notes)| *notes > 0)
    }

    pub fn to_record(self) -> Record<PatternTag, i64> {
        self.present().collect()
    }

    /// The most frequent tags. Between equals the order of the tags decides.
    pub fn top(&self, limit: usize) -> Vec<TagNotes> {
        let mut tags: Vec<_> = self.present().map(|(tag, notes)| TagNotes { tag, notes }).collect();
        tags.sort_by_key(|entry| -entry.notes);
        tags.truncate(limit);
        tags
    }
}

impl FromIterator<TagSet> for TagCounts {
    fn from_iter<I: IntoIterator<Item = TagSet>>(sets: I) -> Self {
        sets.into_iter().fold(Self::default(), |mut counts, tags| {
            counts.add(tags);
            counts
        })
    }
}
