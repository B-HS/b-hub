use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use strum::{EnumString, IntoStaticStr, VariantArray};

use super::{
    constants::{
        CHORD_MIN_KEYS, DENSE_BASELINE_PERCENTILE, DENSE_PERCENTILE, DENSITY_WINDOW_US, FALLBACK_BPM, GAP_TOLERANCE_RATIO, Hand,
        JACK_MAX_GAP_S16, JACK_MIN_RUN, LANE_HANDS, LAST_DENSITY_WINDOW, LN_FOLLOW_S16, MINE_NEAR_S16, NEUTRAL_SCROLL, S16_US_PER_BPM,
        SCRATCH_LANE, SCRATCH_LINK_S16, SCRATCH_RUN_GAP_S16, SCRATCH_RUN_MIN, SOFLAN_BPM_RATIO, SOFLAN_STOP_MIN_US, SOFLAN_TAIL_US,
        STAIR_MAX_GAP_S16, STAIR_MIN_RUN, STREAM_MAX_GAP_S16, STREAM_MIN_RUN, TRILL_MAX_GAP_S16, TRILL_MIN_RUN,
    },
    number::{float, index, is_same, nearest_rank},
};
use crate::javascript::number::deserialize_integer;

/// What a note is part of. Lists of tags have this order.
#[derive(Clone, Copy, Debug, Deserialize, EnumString, Eq, Hash, IntoStaticStr, Ord, PartialEq, PartialOrd, Serialize, VariantArray)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum PatternTag {
    #[serde(rename = "chord_2")]
    #[strum(serialize = "chord_2")]
    Chord2,
    #[serde(rename = "chord_3")]
    #[strum(serialize = "chord_3")]
    Chord3,
    #[serde(rename = "chord_4plus")]
    #[strum(serialize = "chord_4plus")]
    Chord4Plus,
    Jack,
    Trill,
    Stair,
    Stream,
    ScratchSolo,
    ScratchChord,
    ScratchMixed,
    WithScratch,
    ScratchRun,
    LnHead,
    LnEnd,
    LnHoldHit,
    LnReleaseThenHit,
    Soflan,
    Dense,
    MineNear,
}

/// The tags that read lanes, which options like RANDOM rearrange.
pub const LAYOUT_DEPENDENT_TAGS: [PatternTag; 11] = [
    PatternTag::Jack,
    PatternTag::Trill,
    PatternTag::Stair,
    PatternTag::ScratchSolo,
    PatternTag::ScratchChord,
    PatternTag::ScratchMixed,
    PatternTag::WithScratch,
    PatternTag::ScratchRun,
    PatternTag::LnHoldHit,
    PatternTag::LnReleaseThenHit,
    PatternTag::MineNear,
];

const CHORD_TAGS: [PatternTag; 3] = [PatternTag::Chord2, PatternTag::Chord3, PatternTag::Chord4Plus];

impl PatternTag {
    pub fn is_scratch(self) -> bool {
        matches!(
            self,
            Self::ScratchSolo | Self::ScratchChord | Self::ScratchMixed | Self::WithScratch | Self::ScratchRun
        )
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TagSet(u32);

impl TagSet {
    pub fn insert(&mut self, tag: PatternTag) {
        self.0 |= 1 << tag as u32;
    }

    pub fn contains(self, tag: PatternTag) -> bool {
        self.0 & (1 << tag as u32) != 0
    }

    /// The tags in their order.
    pub fn iter(self) -> impl Iterator<Item = PatternTag> {
        PatternTag::VARIANTS.iter().copied().filter(move |tag| self.contains(*tag))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoteKind {
    Normal,
    LongHead,
    /// The end of a long note that is not judged.
    LongEnd,
    /// The end of a long note that is judged.
    ChargeEnd,
    Mine,
}

impl NoteKind {
    pub fn is_judged(self) -> bool {
        matches!(self, Self::Normal | Self::LongHead | Self::ChargeEnd)
    }

    pub fn is_onset(self) -> bool {
        matches!(self, Self::Normal | Self::LongHead)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Note {
    pub time_us: i64,
    pub lane: u8,
    pub kind: NoteKind,
}

/// A place where the tempo is stated. It holds until the next one.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TempoPoint {
    #[serde(rename = "t_us", deserialize_with = "deserialize_integer")]
    pub time_us: i64,
    pub bpm: f64,
    #[serde(deserialize_with = "deserialize_integer")]
    pub stop_us: i64,
    pub scroll: f64,
}

/// A layout of notes ordered by time and then lane, and its tempo ordered by time.
#[derive(Clone, Debug)]
pub struct Pattern {
    pub notes: Vec<Note>,
    pub tempo: Vec<TempoPoint>,
    pub init_bpm: f64,
}

/// Where the first value that is not below this one is.
fn first_at_least(sorted: &[f64], value: f64) -> usize {
    sorted.partition_point(|other| *other < value)
}

/// Where the values that are not above this one end.
fn end_at_most(sorted: &[f64], value: f64) -> usize {
    sorted.partition_point(|other| *other <= value)
}

/// Finds the tempo at a time.
pub struct TempoLookup<'a> {
    tempo: &'a [TempoPoint],
    init_bpm: f64,
}

impl<'a> TempoLookup<'a> {
    pub fn new(pattern: &'a Pattern) -> Self {
        Self {
            tempo: &pattern.tempo,
            init_bpm: pattern.init_bpm,
        }
    }

    fn point_at(&self, time_us: i64) -> Option<&TempoPoint> {
        self.tempo[..self.tempo.partition_point(|point| point.time_us <= time_us)].last()
    }

    pub fn bpm_at(&self, time_us: i64) -> f64 {
        let bpm = self.point_at(time_us).map_or(self.init_bpm, |point| point.bpm);
        [bpm, self.init_bpm].into_iter().find(|bpm| *bpm > 0.0).unwrap_or(FALLBACK_BPM)
    }

    fn scroll_at(&self, time_us: i64) -> f64 {
        self.point_at(time_us).map_or(NEUTRAL_SCROLL, |point| point.scroll)
    }

    /// How long so many sixteenths of the tempo at a time may last.
    fn reach_us(&self, time_us: i64, sixteenths: f64) -> f64 {
        sixteenths * (S16_US_PER_BPM / self.bpm_at(time_us)) * (1.0 + GAP_TOLERANCE_RATIO)
    }

    fn is_within(&self, earlier_us: i64, later_us: i64, sixteenths: f64) -> bool {
        float(later_us - earlier_us) <= self.reach_us(later_us, sixteenths)
    }
}

fn is_tempo_jump(previous_bpm: f64, bpm: f64) -> bool {
    if previous_bpm <= 0.0 || bpm <= 0.0 {
        return !is_same(previous_bpm, bpm);
    }
    previous_bpm.max(bpm) / previous_bpm.min(bpm) >= SOFLAN_BPM_RATIO
}

fn is_long_stop(point: &TempoPoint) -> bool {
    point.stop_us >= SOFLAN_STOP_MIN_US
}

/// Each point with the tempo before it.
fn tempo_steps(pattern: &Pattern) -> impl Iterator<Item = (f64, &TempoPoint)> {
    pattern.tempo.iter().scan(pattern.init_bpm, |previous_bpm, point| {
        Some((std::mem::replace(previous_bpm, point.bpm), point))
    })
}

#[derive(Clone, Copy)]
struct Zone {
    start_us: i64,
    end_us: i64,
}

/// The parts of a chart after a jump of the tempo or a long stop, joined where they overlap.
fn soflan_zones(pattern: &Pattern) -> Vec<Zone> {
    let mut zones = Vec::new();
    for (previous_bpm, point) in tempo_steps(pattern) {
        let end_us = point.time_us + SOFLAN_TAIL_US;
        if is_tempo_jump(previous_bpm, point.bpm) {
            zones.push(Zone {
                start_us: point.time_us,
                end_us,
            });
        }
        if is_long_stop(point) {
            zones.push(Zone {
                start_us: point.time_us,
                end_us: end_us + point.stop_us,
            });
        }
    }
    zones.sort_by_key(|zone| zone.start_us);
    let mut merged: Vec<Zone> = Vec::new();
    for zone in zones {
        match merged.last_mut() {
            Some(last) if zone.start_us <= last.end_us => last.end_us = last.end_us.max(zone.end_us),
            _ => merged.push(zone),
        }
    }
    merged
}

/// Counts the jumps of the tempo and the long stops.
pub fn count_soflan_events(pattern: &Pattern) -> (i64, i64) {
    tempo_steps(pattern).fold((0, 0), |(jumps, stops), (previous_bpm, point)| {
        (
            jumps + i64::from(is_tempo_jump(previous_bpm, point.bpm)),
            stops + i64::from(is_long_stop(point)),
        )
    })
}

#[derive(Clone, Copy, Debug)]
pub struct SoflanEvent {
    pub time_us: i64,
    pub stop_us: i64,
}

/// The places where the tempo jumps, stops for long or scrolls at another speed.
pub fn soflan_events(tempo: &[TempoPoint], init_bpm: f64) -> Vec<SoflanEvent> {
    let mut previous = (init_bpm, NEUTRAL_SCROLL);
    let mut events = Vec::new();
    for point in tempo {
        let (previous_bpm, previous_scroll) = previous;
        if is_tempo_jump(previous_bpm, point.bpm) || is_long_stop(point) || !is_same(point.scroll, previous_scroll) {
            events.push(SoflanEvent {
                time_us: point.time_us,
                stop_us: point.stop_us,
            });
        }
        previous = (point.bpm, point.scroll);
    }
    events
}

/// The second of the chart that a time falls in.
pub fn density_window(time_us: i64) -> usize {
    index(time_us.div_euclid(DENSITY_WINDOW_US).min(LAST_DENSITY_WINDOW))
}

/// How many judged notes each second of the chart has, up to its last one.
pub fn density_window_counts(notes: &[Note]) -> Vec<i64> {
    let windows = || {
        notes
            .iter()
            .filter(|note| note.kind.is_judged())
            .map(|note| density_window(note.time_us))
    };
    let mut counts = vec![0; windows().max().map_or(0, |last| last + 1)];
    for window in windows() {
        counts[window] += 1;
    }
    counts
}

/// The notes of the keys that are hit at one time, by their places in the list.
struct Row {
    time_us: i64,
    /// The lane of the first one.
    lane: u8,
    notes: Vec<usize>,
}

/// Runs of rows with a single key, in which each row continues the run. A row that ends a run may start the next one together with the
/// row before it.
fn single_key_runs(
    rows: &[Row],
    continues: impl Fn(&[Row], &Row) -> bool,
    pairs: impl Fn(&Row, &Row) -> bool,
    min_length: usize,
) -> Vec<&[Row]> {
    let mut runs = Vec::new();
    let mut start = 0;
    for (at, row) in rows.iter().enumerate() {
        let run = &rows[start..at];
        if row.notes.len() != 1 {
            runs.push(run);
            start = at + 1;
            continue;
        }
        if !run.is_empty() && continues(run, row) {
            continue;
        }
        runs.push(run);
        start = if run.last().is_some_and(|previous| pairs(previous, row)) {
            at - 1
        } else {
            at
        };
    }
    runs.push(&rows[start..]);
    runs.retain(|run| run.len() >= min_length);
    runs
}

/// The hand that plays a lane, the scratch being the left one's.
fn playing_hand(lane: u8) -> Option<Hand> {
    let hand = LANE_HANDS.get(usize::from(lane)).copied();
    if hand == Some(Hand::Scratch) { Some(Hand::Left) } else { hand }
}

fn is_same_hand(lane: u8, other_lane: u8) -> bool {
    let (hand, other_hand) = (playing_hand(lane), playing_hand(other_lane));
    hand == other_hand || hand == Some(Hand::Shared) || other_hand == Some(Hand::Shared)
}

#[derive(Clone, Copy)]
struct Hold {
    lane: u8,
    start_us: i64,
    end_us: i64,
}

struct Classifier<'a> {
    pattern: &'a Pattern,
    lookup: TempoLookup<'a>,
    /// The places of the notes that are hit.
    onsets: Vec<usize>,
    rows: Vec<Row>,
    tags: Vec<TagSet>,
}

impl<'a> Classifier<'a> {
    fn new(pattern: &'a Pattern) -> Self {
        let notes = &pattern.notes;
        let onsets: Vec<_> = (0..notes.len()).filter(|index| notes[*index].kind.is_onset()).collect();
        let mut rows: Vec<Row> = Vec::new();
        for index in onsets.iter().copied().filter(|index| notes[*index].lane != SCRATCH_LANE) {
            let Note { time_us, lane, .. } = notes[index];
            match rows.last_mut() {
                Some(row) if row.time_us == time_us => row.notes.push(index),
                _ => rows.push(Row {
                    time_us,
                    lane,
                    notes: vec![index],
                }),
            }
        }
        Self {
            pattern,
            lookup: TempoLookup::new(pattern),
            onsets,
            rows,
            tags: vec![TagSet::default(); notes.len()],
        }
    }

    fn note(&self, index: usize) -> Note {
        self.pattern.notes[index]
    }

    fn is_row_step(&self, previous: &Row, row: &Row, sixteenths: f64) -> bool {
        self.lookup.is_within(previous.time_us, row.time_us, sixteenths)
    }

    fn tag_chords(&mut self) {
        for row in self.rows.iter().filter(|row| row.notes.len() >= CHORD_MIN_KEYS) {
            let tag = CHORD_TAGS[(row.notes.len() - CHORD_MIN_KEYS).min(CHORD_TAGS.len() - 1)];
            for index in &row.notes {
                self.tags[*index].insert(tag);
            }
        }
    }

    fn tag_rows(&mut self, runs: &[Vec<usize>], tag: PatternTag) {
        for index in runs.iter().flatten() {
            self.tags[*index].insert(tag);
        }
    }

    fn trills(&self) -> Vec<Vec<usize>> {
        let pairs = |previous: &Row, row: &Row| previous.lane != row.lane && self.is_row_step(previous, row, TRILL_MAX_GAP_S16);
        let continues = |run: &[Row], row: &Row| {
            pairs(&run[run.len() - 1], row) && run.len().checked_sub(2).is_none_or(|before| run[before].lane == row.lane)
        };
        notes_of(&single_key_runs(&self.rows, continues, pairs, TRILL_MIN_RUN))
    }

    fn stairs(&self) -> Vec<Vec<usize>> {
        let step = |previous: &Row, row: &Row| i16::from(row.lane) - i16::from(previous.lane);
        let pairs = |previous: &Row, row: &Row| step(previous, row).abs() == 1 && self.is_row_step(previous, row, STAIR_MAX_GAP_S16);
        let continues = |run: &[Row], row: &Row| {
            let previous = &run[run.len() - 1];
            pairs(previous, row) && (run.len() < 2 || step(previous, row) == step(&run[0], &run[1]))
        };
        notes_of(&single_key_runs(&self.rows, continues, pairs, STAIR_MIN_RUN))
    }

    /// Notes of one lane with no other row between them.
    fn jacks(&self) -> Vec<Vec<usize>> {
        let mut lanes: BTreeMap<u8, Vec<(usize, usize)>> = BTreeMap::new();
        for (order, row) in self.rows.iter().enumerate() {
            for index in &row.notes {
                lanes.entry(self.note(*index).lane).or_default().push((order, *index));
            }
        }
        let is_linked = |(order, index): &(usize, usize), (next_order, next): &(usize, usize)| {
            *next_order == order + 1
                && self
                    .lookup
                    .is_within(self.note(*index).time_us, self.note(*next).time_us, JACK_MAX_GAP_S16)
        };
        lanes
            .values()
            .flat_map(|onsets| onsets.chunk_by(is_linked))
            .filter(|run| run.len() >= JACK_MIN_RUN)
            .map(|run| run.iter().map(|(_, index)| *index).collect())
            .collect()
    }

    /// The notes of long runs that are no other pattern.
    fn streams(&self) -> Vec<Vec<usize>> {
        let is_plain = |index: &usize| {
            let tags = self.tags[*index];
            !tags.contains(PatternTag::Jack) && !tags.contains(PatternTag::Trill) && !tags.contains(PatternTag::Stair)
        };
        self.rows
            .chunk_by(|previous, row| self.is_row_step(previous, row, STREAM_MAX_GAP_S16))
            .filter(|run| run.len() >= STREAM_MIN_RUN)
            .map(|run| run.iter().flat_map(|row| row.notes.iter().copied()).filter(is_plain).collect())
            .collect()
    }

    fn tag_scratches(&mut self) {
        let (scratches, keys): (Vec<usize>, Vec<usize>) = self.onsets.iter().partition(|index| self.note(**index).lane == SCRATCH_LANE);
        let key_times: Vec<f64> = keys.iter().map(|index| float(self.note(*index).time_us)).collect();
        let row_times: HashSet<i64> = self.rows.iter().map(|row| row.time_us).collect();
        for index in scratches.iter().copied() {
            let time_us = self.note(index).time_us;
            if row_times.contains(&time_us) {
                self.tags[index].insert(PatternTag::ScratchChord);
                continue;
            }
            let reach_us = self.lookup.reach_us(time_us, SCRATCH_LINK_S16);
            let from = first_at_least(&key_times, float(time_us) - reach_us);
            let to = end_at_most(&key_times, float(time_us) + reach_us);
            if from >= to {
                self.tags[index].insert(PatternTag::ScratchSolo);
                continue;
            }
            self.tags[index].insert(PatternTag::ScratchMixed);
            for key in &keys[from..to] {
                self.tags[*key].insert(PatternTag::WithScratch);
            }
        }
        let runs: Vec<Vec<usize>> = scratches
            .chunk_by(|previous, next| {
                self.lookup
                    .is_within(self.note(*previous).time_us, self.note(*next).time_us, SCRATCH_RUN_GAP_S16)
            })
            .filter(|run| run.len() >= SCRATCH_RUN_MIN)
            .map(<[usize]>::to_vec)
            .collect();
        self.tag_rows(&runs, PatternTag::ScratchRun);
    }

    /// Tags the ends of long notes, and says from when to when each was held.
    fn tag_long_notes(&mut self) -> Vec<Hold> {
        let mut heads = HashMap::new();
        let mut holds = Vec::new();
        for (index, note) in self.pattern.notes.iter().enumerate() {
            match note.kind {
                NoteKind::LongHead => {
                    self.tags[index].insert(PatternTag::LnHead);
                    heads.insert(note.lane, note.time_us);
                    continue;
                }
                NoteKind::ChargeEnd => self.tags[index].insert(PatternTag::LnEnd),
                NoteKind::LongEnd => {}
                NoteKind::Normal | NoteKind::Mine => continue,
            }
            if let Some(start_us) = heads.remove(&note.lane) {
                holds.push(Hold {
                    lane: note.lane,
                    start_us,
                    end_us: note.time_us,
                });
            }
        }
        holds
    }

    /// Tags what is hit while a long note is held, and right after one was let go.
    fn tag_holds(&mut self, mut holds: Vec<Hold>) {
        holds.sort_by_key(|hold| hold.end_us);
        let ends = holds.clone();
        let end_times: Vec<f64> = ends.iter().map(|hold| float(hold.end_us)).collect();
        holds.sort_by_key(|hold| hold.start_us);
        let mut upcoming = holds.into_iter().peekable();
        let mut held: Vec<Hold> = Vec::new();
        for index in self.onsets.iter().copied() {
            let Note { time_us, lane, .. } = self.note(index);
            while let Some(hold) = upcoming.next_if(|hold| hold.start_us < time_us) {
                held.push(hold);
            }
            held.retain(|hold| hold.end_us > time_us);
            if held.iter().any(|hold| hold.lane != lane) {
                self.tags[index].insert(PatternTag::LnHoldHit);
            }
            let follow_us = self.lookup.reach_us(time_us, LN_FOLLOW_S16);
            let from = first_at_least(&end_times, float(time_us) - follow_us);
            let to = first_at_least(&end_times, float(time_us));
            if ends[from..to].iter().any(|hold| is_same_hand(lane, hold.lane)) {
                self.tags[index].insert(PatternTag::LnReleaseThenHit);
            }
        }
    }

    /// Tags what the tempo, the density and the mines around a note say about it.
    fn tag_surroundings(&mut self) {
        let notes = &self.pattern.notes;
        let zones = soflan_zones(self.pattern);
        let is_in_zone = |time_us: i64| {
            zones[..zones.partition_point(|zone| zone.start_us <= time_us)]
                .last()
                .is_some_and(|zone| time_us <= zone.end_us)
        };
        let counts = density_window_counts(notes);
        let mut sorted: Vec<f64> = counts.iter().copied().map(float).collect();
        sorted.sort_by(f64::total_cmp);
        let dense_from = nearest_rank(&sorted, DENSE_PERCENTILE);
        let typical = nearest_rank(&sorted, DENSE_BASELINE_PERCENTILE);
        let mines: Vec<f64> = notes
            .iter()
            .filter(|note| note.kind == NoteKind::Mine)
            .map(|note| float(note.time_us))
            .collect();
        for (index, note) in notes.iter().enumerate().filter(|(_, note)| note.kind.is_judged()) {
            let tags = &mut self.tags[index];
            if is_in_zone(note.time_us) || !is_same(self.lookup.scroll_at(note.time_us), NEUTRAL_SCROLL) {
                tags.insert(PatternTag::Soflan);
            }
            let count = float(counts[density_window(note.time_us)]);
            if count >= dense_from && count > typical {
                tags.insert(PatternTag::Dense);
            }
            let time_us = float(note.time_us);
            let reach_us = self.lookup.reach_us(note.time_us, MINE_NEAR_S16);
            if mines
                .get(first_at_least(&mines, time_us - reach_us))
                .is_some_and(|mine| *mine <= time_us + reach_us)
            {
                tags.insert(PatternTag::MineNear);
            }
        }
    }
}

fn notes_of(runs: &[&[Row]]) -> Vec<Vec<usize>> {
    runs.iter()
        .map(|run| run.iter().flat_map(|row| row.notes.iter().copied()).collect())
        .collect()
}

/// Tags each note of a layout of seven keys and a scratch. A note that is not judged has no tags.
pub fn classify_pattern(pattern: &Pattern) -> Vec<TagSet> {
    let mut classifier = Classifier::new(pattern);
    classifier.tag_chords();
    let trills = classifier.trills();
    classifier.tag_rows(&trills, PatternTag::Trill);
    let stairs = classifier.stairs();
    classifier.tag_rows(&stairs, PatternTag::Stair);
    let jacks = classifier.jacks();
    classifier.tag_rows(&jacks, PatternTag::Jack);
    let streams = classifier.streams();
    classifier.tag_rows(&streams, PatternTag::Stream);
    classifier.tag_scratches();
    let holds = classifier.tag_long_notes();
    classifier.tag_holds(holds);
    classifier.tag_surroundings();
    classifier.tags
}
