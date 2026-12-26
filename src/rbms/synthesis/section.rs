//! Lays the notes of a section. Whatever draws a random number has to do so in the order of the original.

use super::{
    bms::SCRATCH_LANE,
    board::{Board, LaidNote},
    kind::PatternKind,
    random::Random,
    spec::{HOLD_BEATS, LaneHint, MAX_FILLED_ROW_NOTES, SectionPlan},
    timing::{BEAT_TICKS, MEASURE_TICKS, SIXTEENTH_TICKS},
};

/// How many rows without room may be carried on.
const MAX_ROW_DEBT: f64 = 2.0;
/// A hit after a scratch or a long note follows by so much.
const FOLLOW_TICKS: u32 = SIXTEENTH_TICKS;
const WIDE_GAP: usize = 3;
const ADJACENT_GAP: usize = 1;

const STREAM_ROWS: usize = 16;
const TRILL_ROWS: usize = 8;
const JACK_ROWS: usize = 4;
const CHORD_JACK_ROWS: usize = 3;
/// The scratches of a run, which end with a key.
const RUN_SCRATCHES: usize = 4;
const MIN_STAIR_ROWS: usize = 4;

/// At most this part of the scratches of a section become keys, and only so far away from other rows.
const SOLO_KEY_SHARE: f64 = 0.25;
const SOLO_KEY_GAP_TICKS: u32 = 2 * SIXTEENTH_TICKS;
/// The lengths that are tried when a longer note does not fit.
const RELEASE_HOLD_TICKS: [u32; 3] = [BEAT_TICKS, BEAT_TICKS / 2, BEAT_TICKS / 4];
const MIN_LONG_CELLS: u32 = 2;

/// Where a section may lay its rows.
pub struct Cells {
    /// The finest grid that a measure uses.
    pub grid: u32,
    pub ticks: Vec<u32>,
    /// How much of a row falls on each cell.
    pub shares: Vec<f64>,
    /// How many keys a row on each cell gains.
    pub chord_shares: Vec<f64>,
    /// The length of the cells of each measure.
    pub cell_ticks: Vec<u32>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Hand {
    Left,
    Right,
}

impl Hand {
    fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    /// Either hand may take the key in the middle, so it belongs to neither.
    fn lanes(self) -> &'static [usize] {
        match self {
            Self::Left => &[0, 1, 2],
            Self::Right => &[4, 5, 6],
        }
    }
}

impl LaneHint {
    fn lanes(self) -> &'static [usize] {
        match self {
            Self::All | Self::Wide | Self::Adjacent => &[0, 1, 2, 3, 4, 5, 6],
            Self::Left => &[0, 1, 2, 3],
            Self::Right => &[3, 4, 5, 6],
            Self::Center => &[1, 2, 3, 4, 5],
        }
    }

    fn prefers_gap(self, gap: usize) -> bool {
        match self {
            Self::Wide => gap >= WIDE_GAP,
            Self::Adjacent => gap == ADJACENT_GAP,
            _ => true,
        }
    }
}

fn without(lanes: &[usize], left_out: &[usize]) -> Vec<usize> {
    lanes.iter().copied().filter(|lane| !left_out.contains(lane)).collect()
}

/// Gives a cell a row whenever the shares have gathered a whole one.
fn spread(shares: &[f64]) -> Vec<usize> {
    let mut gathered = 0.0;
    let cells = shares.iter().enumerate().filter(|(_, share)| {
        gathered += **share;
        let is_whole = gathered >= 1.0;
        if is_whole {
            gathered -= 1.0;
        }
        is_whole
    });
    cells.map(|(cell, _)| cell).collect()
}

/// Lays single keys that avoid those of the two rows before, so that no jack or trill forms by chance.
struct SingleKeys {
    lanes: &'static [usize],
    recent: Vec<usize>,
}

impl SingleKeys {
    fn new(lanes: &'static [usize]) -> Self {
        Self { lanes, recent: Vec::new() }
    }

    /// Tells whether there was room.
    fn lay(&mut self, layer: &mut Layer<'_>, tick: u32) -> bool {
        let free = layer.free_lanes(self.lanes, tick, tick);
        let fresh = without(&free, &self.recent);
        let pool = if fresh.is_empty() { free } else { fresh };
        if pool.is_empty() {
            return false;
        }
        let hint = layer.section.lane_hint;
        let preferred: Vec<_> = match self.recent.last() {
            Some(previous) => pool
                .iter()
                .copied()
                .filter(|lane| hint.prefers_gap(lane.abs_diff(*previous)))
                .collect(),
            None => Vec::new(),
        };
        let lane = layer.random.item(if preferred.is_empty() { &pool } else { &preferred });
        layer.lay_note(lane, tick);
        self.recent.push(lane);
        if self.recent.len() > 2 {
            self.recent.remove(0);
        }
        true
    }
}

/// Lays one section onto a board.
pub struct Layer<'a> {
    section: &'a SectionPlan,
    cells: &'a Cells,
    board: &'a mut Board,
    random: Random,
    lanes: &'static [usize],
}

impl<'a> Layer<'a> {
    pub fn new(seed: u32, section: &'a SectionPlan, cells: &'a Cells, board: &'a mut Board) -> Self {
        Self {
            section,
            cells,
            board,
            random: Random::of_section(seed, section.index),
            lanes: section.lane_hint.lanes(),
        }
    }

    /// Lays all notes, and returns how many keys were added to rows.
    pub fn lay(mut self) -> usize {
        let from = self.board.notes.len();
        match self.section.kind {
            PatternKind::Stream => self.lay_stream(),
            PatternKind::ChordStream => self.lay_chord_stream(),
            PatternKind::Trill => self.lay_trill(),
            PatternKind::Stair => self.lay_stair(),
            PatternKind::Jack => self.lay_repeated_runs(JACK_ROWS, 1),
            PatternKind::ChordJack => self.lay_repeated_runs(CHORD_JACK_ROWS, self.section.chord_size as usize),
            PatternKind::ScratchSolo => self.lay_scratch_solo(),
            PatternKind::ScratchMixed => self.lay_scratch_mixed(),
            PatternKind::ScratchRun => self.lay_scratch_run(),
            PatternKind::LnHold => self.lay_holds(),
            PatternKind::LnRelease => self.lay_releases(),
            PatternKind::Burst => self.lay_singles(),
            PatternKind::Rest => self.lay_rest(),
        }
        let chord_keys = self.fill_chords(from);
        if self.section.scratch_ratio > 0.0 && !self.section.kind.lays_scratches() {
            self.add_scratches(from);
        }
        if self.section.ln_ratio > 0.0 && !self.section.kind.lays_long_notes() {
            self.add_long_notes(from);
        }
        chord_keys
    }

    fn free_lanes(&self, lanes: &[usize], from: u32, to: u32) -> Vec<usize> {
        lanes.iter().copied().filter(|lane| self.board.is_free(*lane, from, to)).collect()
    }

    fn lay_note(&mut self, lane: usize, tick: u32) {
        self.board.lay(LaidNote {
            tick,
            lane,
            end_tick: None,
        });
    }

    fn lay_long_note(&mut self, lane: usize, tick: u32, end_tick: u32) {
        self.board.lay(LaidNote {
            tick,
            lane,
            end_tick: Some(end_tick),
        });
    }

    fn lay_if_free(&mut self, lane: usize, tick: u32) -> bool {
        let is_free = self.board.is_free(lane, tick, tick);
        if is_free {
            self.lay_note(lane, tick);
        }
        is_free
    }

    /// The length of a cell at a tick.
    fn cell_ticks_at(&self, tick: u32) -> u32 {
        let measure = (tick / MEASURE_TICKS).saturating_sub(self.section.measure_from) as usize;
        self.cells.cell_ticks[measure.min(self.cells.cell_ticks.len() - 1)]
    }

    /// Lays rows like [`spread`], but carries those without room on to the next cells.
    fn lay_rows(&mut self, mut lay_at: impl FnMut(&mut Self, u32, usize) -> bool) {
        let cells = self.cells;
        let mut gathered = 0.0;
        let mut row = 0;
        for (tick, share) in cells.ticks.iter().zip(&cells.shares) {
            gathered = MAX_ROW_DEBT.min(gathered + share);
            if gathered >= 1.0 && lay_at(self, *tick, row) {
                gathered -= 1.0;
                row += 1;
            }
        }
    }

    /// Finds the ticks of runs of rows on cells next to each other. Each run begins where the first of its rows would be.
    fn find_runs<T>(&mut self, mut plan: impl FnMut(&mut Random) -> (usize, T)) -> Vec<(&'a [u32], T)> {
        let ticks = &self.cells.ticks;
        let row_cells = spread(&self.cells.shares);
        let gap = usize::from(self.section.kind == PatternKind::Trill);
        let mut runs = Vec::new();
        let (mut at, mut next_free) = (0, 0);
        while at < row_cells.len() {
            let (length, data) = plan(&mut self.random);
            let start = row_cells[at].max(next_free);
            let rows = length.min(row_cells.len() - at).min(ticks.len().saturating_sub(start));
            if rows > 0 {
                runs.push((&ticks[start..start + rows], data));
            }
            next_free = start + rows + gap;
            at += length;
        }
        runs
    }

    fn find_equal_runs(&mut self, rows: usize) -> Vec<&'a [u32]> {
        self.find_runs(|_| (rows, ())).into_iter().map(|(run, ())| run).collect()
    }

    fn lay_stream(&mut self) {
        let mut keys = SingleKeys::new(self.lanes);
        for tick in self.find_equal_runs(STREAM_ROWS).concat() {
            keys.lay(self, tick);
        }
    }

    fn lay_singles(&mut self) {
        let mut keys = SingleKeys::new(self.lanes);
        self.lay_rows(|layer, tick, _| keys.lay(layer, tick));
    }

    /// Draws so many of the free lanes, and only those that were not left out while there are enough.
    fn draw_lanes(&mut self, free: &[usize], left_out: &[usize], count: usize) -> Vec<usize> {
        let mut drawn = self.random.take(without(free, left_out), count);
        let missing = count - drawn.len();
        drawn.extend(self.random.take(without(free, &drawn), missing));
        drawn
    }

    fn lay_chord_stream(&mut self) {
        let mut previous = Vec::new();
        self.lay_rows(|layer, tick, _| {
            let free = layer.free_lanes(layer.lanes, tick, tick);
            let row = layer.draw_lanes(&free, &previous, layer.section.chord_size as usize);
            for lane in &row {
                layer.lay_note(*lane, tick);
            }
            let is_laid = !row.is_empty();
            if is_laid {
                previous = row;
            }
            is_laid
        });
    }

    fn lay_trill(&mut self) {
        let pairs = |fits: &dyn Fn(usize) -> bool| -> Vec<_> {
            let firsts = self.lanes.iter().enumerate();
            firsts
                .flat_map(|(index, first)| self.lanes[index + 1..].iter().map(move |second| (*first, *second)))
                .filter(|(first, second)| fits(second - first))
                .collect()
        };
        let hint = self.section.lane_hint;
        let hinted = pairs(&|gap| hint.prefers_gap(gap));
        let pairs = if hinted.is_empty() { pairs(&|_| true) } else { hinted };
        for run in self.find_equal_runs(TRILL_ROWS) {
            let (first, second) = self.random.item(&pairs);
            let lanes = if self.random.draw() < 0.5 {
                [first, second]
            } else {
                [second, first]
            };
            for (tick, lane) in run.iter().zip(lanes.into_iter().cycle()) {
                self.lay_if_free(lane, *tick);
            }
        }
    }

    /// Lays stairs from a random key toward one of the ends.
    fn lay_stair(&mut self) {
        let lanes = self.lanes;
        let (low, high) = (lanes[0], lanes[lanes.len() - 1]);
        let shortest = MIN_STAIR_ROWS.min(high - low + 1);
        let runs = self.find_runs(|random| {
            let is_rising = random.draw() < 0.5;
            let room = |lane: usize| if is_rising { high - lane + 1 } else { lane - low + 1 };
            let starts: Vec<_> = lanes.iter().copied().filter(|lane| room(*lane) >= shortest).collect();
            let start = random.item(&starts);
            (room(start), (is_rising, start))
        });
        for (run, (is_rising, start)) in runs {
            for (row, tick) in run.iter().enumerate() {
                self.lay_if_free(if is_rising { start + row } else { start - row }, *tick);
            }
        }
    }

    /// Lays runs that repeat the same keys, each run on others than the one before.
    fn lay_repeated_runs(&mut self, rows: usize, size: usize) {
        let mut previous = Vec::new();
        for run in self.find_equal_runs(rows) {
            let free = self.free_lanes(self.lanes, run[0], run[0]);
            let lanes = self.draw_lanes(&free, &previous, size);
            for tick in run {
                for lane in &lanes {
                    self.lay_if_free(*lane, *tick);
                }
            }
            previous = lanes;
        }
    }

    /// Lays scratches, some of which become keys where no other row is near.
    fn lay_scratch_solo(&mut self) {
        let ticks: Vec<_> = spread(&self.cells.shares).into_iter().map(|cell| self.cells.ticks[cell]).collect();
        let mut single_keys = SingleKeys::new(self.lanes);
        let (mut scratches, mut keys) = (0, 0);
        for (row, tick) in ticks.iter().enumerate() {
            let is_apart = |other: Option<&u32>| other.is_none_or(|other| tick.abs_diff(*other) >= SOLO_KEY_GAP_TICKS);
            let is_key = is_apart(row.checked_sub(1).map(|before| &ticks[before]))
                && is_apart(ticks.get(row + 1))
                && f64::from(keys + 1) <= SOLO_KEY_SHARE * f64::from(scratches);
            if is_key && single_keys.lay(self, *tick) {
                keys += 1;
            } else if self.lay_if_free(SCRATCH_LANE, *tick) {
                scratches += 1;
            }
        }
    }

    /// Lays a scratch with each key, in turns a little later.
    fn lay_scratch_mixed(&mut self) {
        let mut keys = SingleKeys::new(self.lanes);
        let end_tick = self.section.end_tick();
        self.lay_rows(|layer, tick, row| {
            if !keys.lay(layer, tick) {
                return false;
            }
            let later = tick + FOLLOW_TICKS;
            let places = if later >= end_tick {
                &[tick][..]
            } else if row % 2 == 0 {
                &[later, tick]
            } else {
                &[tick, later]
            };
            places.iter().any(|tick| layer.lay_if_free(SCRATCH_LANE, *tick));
            true
        });
    }

    fn lay_scratch_run(&mut self) {
        let mut keys = SingleKeys::new(self.lanes);
        for run in self.find_equal_runs(RUN_SCRATCHES + 1) {
            for (row, tick) in run.iter().enumerate() {
                if row < RUN_SCRATCHES {
                    self.lay_if_free(SCRATCH_LANE, *tick);
                } else {
                    keys.lay(self, *tick);
                }
            }
        }
    }

    /// Lets the hands take turns at holding a note, while the other one plays single keys.
    fn lay_holds(&mut self) {
        let block_ticks = HOLD_BEATS * BEAT_TICKS;
        let (start_tick, end_tick) = (self.section.start_tick(), self.section.end_tick());
        let first_hand = self.random.item(&[Hand::Left, Hand::Right]);
        let hand_at = |tick: u32| {
            let block = (tick - start_tick) / block_ticks;
            if block.is_multiple_of(2) { first_hand } else { first_hand.other() }
        };
        let last_end = end_tick - self.cell_ticks_at(end_tick - 1);
        for tick in (start_tick..end_tick).step_by(block_ticks as usize) {
            let hold_end = last_end.min(tick + block_ticks);
            let lanes = self.free_lanes(hand_at(tick).lanes(), tick, hold_end);
            if hold_end > tick && !lanes.is_empty() {
                let lane = self.random.item(&lanes);
                self.lay_long_note(lane, tick, hold_end);
            }
        }
        let mut left = SingleKeys::new(Hand::Left.lanes());
        let mut right = SingleKeys::new(Hand::Right.lanes());
        self.lay_rows(|layer, tick, _| match hand_at(tick) {
            Hand::Left => right.lay(layer, tick),
            Hand::Right => left.lay(layer, tick),
        });
    }

    /// Lays long notes, each with a hit of the same hand after its end.
    fn lay_releases(&mut self) {
        let mut hand = self.random.item(&[Hand::Left, Hand::Right]);
        self.lay_rows(|layer, tick, _| {
            let tries = RELEASE_HOLD_TICKS.into_iter().flat_map(|hold| [(hand, hold), (hand.other(), hold)]);
            let laid = tries.into_iter().find(|(hand, hold)| layer.lay_release(*hand, tick, *hold));
            if let Some((laid, _)) = laid {
                hand = laid.other();
            }
            laid.is_some()
        });
    }

    fn lay_release(&mut self, hand: Hand, tick: u32, hold_ticks: u32) -> bool {
        let end_tick = tick + hold_ticks;
        let hit_tick = end_tick + FOLLOW_TICKS;
        if hit_tick >= self.section.end_tick() {
            return false;
        }
        let hold_lanes = self.free_lanes(hand.lanes(), tick, end_tick);
        if hold_lanes.is_empty() {
            return false;
        }
        // The draw counts even if nothing is laid.
        let hold_lane = self.random.item(&hold_lanes);
        let hit_lanes = self.free_lanes(&without(hand.lanes(), &[hold_lane]), hit_tick, hit_tick);
        if hit_lanes.is_empty() {
            return false;
        }
        self.lay_long_note(hold_lane, tick, end_tick);
        let hit_lane = self.random.item(&hit_lanes);
        self.lay_note(hit_lane, hit_tick);
        true
    }

    fn lay_rest(&mut self) {
        let lanes = self.lanes;
        let mut next = 0;
        self.lay_rows(|layer, tick, _| {
            let mut order = (0..lanes.len()).map(|offset| (next + offset) % lanes.len());
            let Some(at) = order.find(|at| layer.lay_if_free(lanes[*at], tick)) else {
                return false;
            };
            next = (at + 1) % lanes.len();
            true
        });
    }

    /// Adds keys to rows where the density asks for more than a row on every cell. They go to the other hand and away from the rows
    /// before and after if they can. Returns how many were added.
    fn fill_chords(&mut self, from: usize) -> usize {
        let mut rows: Vec<(u32, Vec<usize>)> = Vec::new();
        let mut laid = self.board.notes[from..].to_vec();
        laid.sort_by_key(|note| note.tick);
        for note in laid {
            match rows.last_mut() {
                Some((tick, lanes)) if *tick == note.tick => lanes.push(note.lane),
                _ => rows.push((note.tick, vec![note.lane])),
            }
        }
        let mut gathered = 0.0;
        let mut previous: Vec<usize> = Vec::new();
        let mut added = 0;
        for (at, (tick, row)) in rows.iter().enumerate() {
            let share = self
                .cells
                .ticks
                .binary_search(tick)
                .map_or(0.0, |cell| self.cells.chord_shares[cell]);
            gathered = (gathered + share).min(MAX_FILLED_ROW_NOTES as f64);
            let count = (gathered.floor() as usize).min(MAX_FILLED_ROW_NOTES.saturating_sub(row.len()));
            let mut filled = row.clone();
            if count > 0 {
                let next = rows.get(at + 1).map_or(&[][..], |(_, lanes)| lanes);
                let picked = self.pick_chord_keys(*tick, row, &[&previous, next].concat(), count);
                for lane in &picked {
                    self.lay_note(*lane, *tick);
                }
                gathered -= picked.len() as f64;
                added += picked.len();
                filled.extend(picked);
            }
            previous = filled;
        }
        added
    }

    fn pick_chord_keys(&mut self, tick: u32, row: &[usize], near: &[usize], count: usize) -> Vec<usize> {
        let other_hand = match row[0] {
            0..=2 | SCRATCH_LANE => Hand::Right.lanes().to_vec(),
            4..=6 => Hand::Left.lanes().to_vec(),
            _ => [Hand::Left.lanes(), Hand::Right.lanes()].concat(),
        };
        let hinted: Vec<_> = other_hand.iter().copied().filter(|lane| self.lanes.contains(lane)).collect();
        let tiers = [&hinted[..], self.lanes, &other_hand];
        let mut picked = Vec::new();
        for left_out in [near, &[]] {
            for tier in tiers {
                let free = self.free_lanes(tier, tick, tick);
                let pool = without(&free, &[row, &picked, left_out].concat());
                picked.extend(self.random.take(pool, count - picked.len()));
            }
        }
        picked
    }

    /// Lets scratches join rows of keys by chance.
    fn add_scratches(&mut self, from: usize) {
        let notes = self.board.notes[from..].iter().filter(|note| note.lane != SCRATCH_LANE);
        let mut ticks: Vec<_> = notes.map(|note| note.tick).collect();
        ticks.sort_unstable();
        ticks.dedup();
        for tick in ticks {
            if self.random.draw() < self.section.scratch_ratio {
                self.lay_if_free(SCRATCH_LANE, tick);
            }
        }
    }

    /// Turns keys into long notes of up to a beat by chance.
    fn add_long_notes(&mut self, from: usize) {
        let end_tick = self.section.end_tick();
        for index in from..self.board.notes.len() {
            let note = self.board.notes[index];
            let can_be_long = note.end_tick.is_none() && note.lane != SCRATCH_LANE;
            if !can_be_long || self.random.draw() >= self.section.ln_ratio {
                continue;
            }
            let cell_ticks = self.cell_ticks_at(note.tick);
            let shortest = BEAT_TICKS.min(MIN_LONG_CELLS * cell_ticks);
            let lengths = (BEAT_TICKS - shortest) / cell_ticks + 1;
            let hold_end = note.tick + shortest + self.random.index(lengths as usize) as u32 * cell_ticks;
            if hold_end < end_tick && self.board.is_free(note.lane, note.tick + 1, hold_end) {
                self.board.lengthen(index, hold_end);
            }
        }
    }
}
