use super::{
    bms::{self, Note, NoteKind},
    board::{Board, LaidNote},
    curve::{Curve, Limit, Mean, body_percentile, noise_seed},
    kind::PatternKind,
    section::{Cells, Layer},
    spec::{BURST_HIGH, MAX_FILLED_ROW_NOTES, MAX_REST_NPS, MIN_NPS, SectionPlan, SpecInput, cells_per_second},
    timing::{CHART_US, MEASURE_TICKS, TAIL_US, Tempo, Timeline, measure_us, position},
};

const BURST_LOW: f64 = 0.4;
const MIN_REST_NPS: f64 = 1.0;
/// How dense the warm-up is, compared to the mean of the body.
const WARMUP_DENSITY: f64 = 0.7;
/// Densities are taken over two seconds with the note in the middle.
const HALF_WINDOW_US: i64 = 1_000_000;
const MICROS_PER_SECOND: f64 = 1_000_000.0;
/// A chart without a note in one of these reads as one for five keys. The last one is tried first.
const SEVEN_KEY_LANES: [usize; 2] = [6, 5];

/// Knows when each tick is played, before the fractions are cut off.
struct Clock {
    /// The start and the tempo of each measure.
    measures: Vec<(f64, f64)>,
}

impl Clock {
    fn new(input: &SpecInput) -> Self {
        let last_measure = input
            .sections
            .iter()
            .map(|section| section.measure_from + section.measure_count)
            .max();
        let mut start = 0.0;
        let measures = (0..=last_measure.unwrap_or_default()).map(|measure| {
            let mut sections = input.sections.iter();
            let section = sections.find(|section| (section.measure_from..section.measure_from + section.measure_count).contains(&measure));
            let bpm = section.map_or(f64::from(input.base_bpm), |section| section.bpm);
            let from = start;
            start += measure_us(bpm);
            (from, bpm)
        });
        Self {
            measures: measures.collect(),
        }
    }

    fn time_at(&self, tick: u32) -> f64 {
        let measure = (tick / MEASURE_TICKS).min(self.measures.len() as u32 - 1);
        let (start, bpm) = self.measures[measure as usize];
        start + (f64::from(tick - measure * MEASURE_TICKS) / f64::from(MEASURE_TICKS)) * measure_us(bpm)
    }
}

/// The measures of a burst are dense and sparse in turns.
fn burst_factor(section: &SectionPlan, is_even_measure: bool) -> f64 {
    match (section.kind, is_even_measure) {
        (PatternKind::Burst, true) => BURST_HIGH,
        (PatternKind::Burst, false) => BURST_LOW,
        _ => 1.0,
    }
}

/// One way to lay a chart.
pub struct Chart {
    /// The mean density that was asked for.
    pub mean: f64,
    /// The finest grid of each section, and how many keys its rows gained.
    pub sections: Vec<(u32, usize)>,
    pub board: Board,
    pub notes: Vec<Note>,
    pub timeline: Timeline,
    /// The density that nine of ten notes of the body do not exceed.
    pub body_p90: f64,
}

/// Lays charts that only differ in their mean density.
pub struct ChartLayout<'a> {
    input: &'a SpecInput,
    clock: Clock,
    curve: Curve,
    pub noise_seed: u32,
    pub mean: Mean,
}

impl<'a> ChartLayout<'a> {
    pub fn new(input: &'a SpecInput) -> Self {
        let clock = Clock::new(input);
        let body: Vec<_> = input.sections.iter().filter(|section| !section.is_warmup()).collect();
        let last = &input.sections[input.sections.len() - 1];
        let from_us = clock.time_at(body.first().unwrap_or(&&input.sections[0]).start_tick());
        let to_us = (CHART_US - TAIL_US).min(clock.time_at(last.end_tick()));
        let noise_seed = noise_seed(input.seed);
        let curve = Curve::new(input.bounds.shape, noise_seed, from_us, to_us);
        let limit_at = |time_us: f64| {
            let section = body.iter().find(|section| time_us < clock.time_at(section.end_tick()));
            let section = section.or(body.last()).unwrap_or(&last);
            let measure = ((time_us - clock.time_at(section.start_tick())) / measure_us(section.bpm)).floor();
            Limit {
                ceiling: section.filled_max_nps(),
                modulation: burst_factor(section, measure % 2.0 == 0.0),
            }
        };
        let mean = curve.solve_mean(limit_at, input.bounds.p90_target);
        Self {
            input,
            clock,
            curve,
            noise_seed,
            mean,
        }
    }

    /// The density that a section is laid with at a tick.
    pub fn density_at(&self, mean: f64, section: &SectionPlan, tick: u32) -> f64 {
        if !section.is_warmup() {
            return section.filled_max_nps().min(mean * self.curve.factor_at(self.clock.time_at(tick)));
        }
        let nps = section.max_nps().min(MIN_NPS.max(mean * WARMUP_DENSITY));
        if section.kind == PatternKind::Rest {
            nps.clamp(MIN_REST_NPS, MAX_REST_NPS)
        } else {
            nps
        }
    }

    /// Divides each measure as coarsely as its densest rows allow.
    fn divide(&self, mean: f64, section: &SectionPlan) -> Cells {
        let notes_per_row = section.notes_per_row();
        let mut cells = Cells {
            grid: 0,
            ticks: Vec::new(),
            shares: Vec::new(),
            chord_shares: Vec::new(),
            cell_ticks: Vec::new(),
        };
        for offset in 0..section.measure_count {
            let first_tick = section.start_tick() + offset * MEASURE_TICKS;
            let factor = burst_factor(section, offset.is_multiple_of(2));
            let rows_at = |tick: u32| ((self.density_at(mean, section, tick) - section.extra_nps()).max(0.0) / notes_per_row) * factor;
            let ticks = first_tick..first_tick + MEASURE_TICKS;
            let busiest = ticks.clone().map(rows_at).fold(f64::NEG_INFINITY, f64::max) / section.run_fill();
            let grids = section.kind.grids();
            let fitting = grids.iter().find(|grid| cells_per_second(**grid, section.bpm) >= busiest);
            let grid = *fitting.or(grids.last()).expect("every kind has a grid");
            let cell_ticks = MEASURE_TICKS / grid;
            let max_cells = cells_per_second(grid, section.bpm);
            let max_rows = max_cells * section.run_fill();
            for tick in ticks.step_by(cell_ticks as usize) {
                let rows = rows_at(tick);
                let chord_share = ((rows / max_rows - 1.0) * notes_per_row).clamp(0.0, (MAX_FILLED_ROW_NOTES - 1) as f64);
                cells.ticks.push(tick);
                cells.shares.push((rows / max_cells).min(1.0));
                cells.chord_shares.push(if section.kind.gains_chords() { chord_share } else { 0.0 });
            }
            cells.grid = cells.grid.max(grid);
            cells.cell_ticks.push(cell_ticks);
        }
        cells
    }

    pub fn lay(&self, mean: f64) -> Chart {
        let mut laid = Board::default();
        let sections = self.input.sections.iter().map(|section| {
            let cells = self.divide(mean, section);
            (cells.grid, Layer::new(self.input.seed, section, &cells, &mut laid).lay())
        });
        let sections = sections.collect();
        let is_before_tail = |note: &LaidNote| self.clock.time_at(note.end_tick.unwrap_or(note.tick)) < CHART_US - TAIL_US;
        let mut board: Board = laid.notes.into_iter().filter(is_before_tail).collect();
        ensure_seven_keys(&mut board);

        let mut notes: Vec<_> = board.notes.iter().flat_map(|note| write_notes(*note)).collect();
        notes.sort_unstable();
        let tempo = Tempo::new(self.input.base_bpm, &self.input.sections);
        let timeline = Timeline::new(&bms::write_lines(&tempo, &notes), &tempo);
        // The end of a long note is not judged.
        let judged = notes.iter().filter(|note| note.kind != NoteKind::LongEnd);
        let times: Vec<_> = judged.map(|note| timeline.time_at(position(note.tick))).collect();
        let body_densities = times
            .iter()
            .filter(|time_us| **time_us as f64 >= self.curve.from_us)
            .map(|time_us| local_density(&times, *time_us));
        let body_p90 = body_percentile(body_densities.collect());
        Chart {
            mean,
            sections,
            board,
            notes,
            timeline,
            body_p90,
        }
    }
}

fn write_notes(note: LaidNote) -> Vec<Note> {
    let write = |tick, kind| Note {
        tick,
        lane: note.lane,
        kind,
    };
    match note.end_tick {
        Some(end_tick) => vec![write(note.tick, NoteKind::LongHead), write(end_tick, NoteKind::LongEnd)],
        None => vec![write(note.tick, NoteKind::Normal)],
    }
}

/// Counts the notes in a second around a time. The window ends with the chart, whose start and end would look sparse otherwise.
fn local_density(sorted_times: &[i64], time_us: i64) -> f64 {
    let before = |time_us: i64| sorted_times.partition_point(|other| *other < time_us);
    let (from_us, to_us) = (time_us - HALF_WINDOW_US, time_us + HALF_WINDOW_US);
    let count = before(to_us) - before(from_us);
    let end_us = sorted_times.last().map_or(1, |last| last + 1);
    let length_us = to_us.min(end_us).max(time_us + 1) - from_us.max(0);
    (count as f64 * MICROS_PER_SECOND) / length_us as f64
}

/// Adds a note to the last row with room if the chart would read as one for five keys.
fn ensure_seven_keys(board: &mut Board) {
    let is_seventh = |note: &LaidNote| note.end_tick.is_none() && SEVEN_KEY_LANES.contains(&note.lane);
    if board.notes.iter().any(is_seventh) {
        return;
    }
    let mut ticks: Vec<_> = board.notes.iter().map(|note| note.tick).collect();
    ticks.sort_unstable();
    let mut places = ticks.into_iter().rev().flat_map(|tick| SEVEN_KEY_LANES.map(|lane| (tick, lane)));
    if let Some((tick, lane)) = places.find(|(tick, lane)| board.is_free(*lane, *tick, *tick)) {
        board.lay(LaidNote {
            tick,
            lane,
            end_tick: None,
        });
    }
}
