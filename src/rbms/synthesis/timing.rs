use super::{bms::Line, spec::SectionPlan};

/// A chart lasts a minute, in microseconds. No note is laid in the tail.
pub const CHART_US: f64 = 60_000_000.0;
pub const TAIL_US: f64 = 1_000_000.0;
pub const BEATS_PER_MEASURE: f64 = 4.0;
pub const SECONDS_PER_MINUTE: f64 = 60.0;
/// The smallest number that all grids divide, so that every cell begins at a whole tick.
pub const MEASURE_TICKS: u32 = 96;
pub const BEAT_TICKS: u32 = MEASURE_TICKS / 4;
pub const SIXTEENTH_TICKS: u32 = MEASURE_TICKS / 16;

const MEASURE_US_AT_ONE_BPM: f64 = 240_000_000.0;

pub fn measure_us(bpm: f64) -> f64 {
    MEASURE_US_AT_ONE_BPM / bpm
}

/// The place of a tick, counted in measures.
pub fn position(tick: u32) -> f64 {
    f64::from(tick / MEASURE_TICKS) + f64::from(tick % MEASURE_TICKS) / f64::from(MEASURE_TICKS)
}

/// The tempos of a chart.
pub struct Tempo {
    base: f64,
    /// The measures at which the tempo changes.
    pub changes: Vec<(u32, f64)>,
    /// Every tempo that the chart changes to, the slowest first.
    pub definitions: Vec<f64>,
}

impl Tempo {
    pub fn new<'a>(base_bpm: u32, sections: impl IntoIterator<Item = &'a SectionPlan>) -> Self {
        let base = f64::from(base_bpm);
        let mut current = base;
        let mut changes = Vec::new();
        for section in sections {
            if section.bpm != current {
                current = section.bpm;
                changes.push((section.measure_from, current));
            }
        }
        let mut definitions: Vec<_> = changes.iter().map(|(_, bpm)| *bpm).collect();
        definitions.sort_by(f64::total_cmp);
        definitions.dedup();
        Self {
            base,
            changes,
            definitions,
        }
    }

    fn at_measure(&self, measure: u32) -> Option<f64> {
        self.changes.iter().find(|(from, _)| *from == measure).map(|(_, bpm)| *bpm)
    }
}

struct Point {
    position: f64,
    time_us: i64,
    bpm: f64,
}

impl Point {
    /// The game cuts off the fraction at every point, so that times must be added up in the same steps.
    fn time_at(&self, position: f64) -> i64 {
        self.time_us + ((MEASURE_US_AT_ONE_BPM * (position - self.position)) / self.bpm) as i64
    }
}

/// The times at which the game plays a chart. It has a point at the start of each measure and at each object.
pub struct Timeline {
    points: Vec<Point>,
    /// Times and tempos of the points at which the tempo changes.
    pub changes: Vec<(i64, f64)>,
}

impl Timeline {
    pub fn new(lines: &[Line], tempo: &Tempo) -> Self {
        let last_measure = lines.iter().map(|line| line.measure).max().unwrap_or_default();
        let mut positions: Vec<_> = (0..=last_measure).map(f64::from).collect();
        positions.extend(lines.iter().flat_map(Line::positions));
        positions.sort_by(f64::total_cmp);
        positions.dedup();

        let mut points: Vec<Point> = Vec::with_capacity(positions.len());
        let mut changes = Vec::new();
        for position in positions {
            let (time_us, previous) = points.last().map_or((0, tempo.base), |point| (point.time_at(position), point.bpm));
            let is_start = position.fract() == 0.0;
            let bpm = is_start.then(|| tempo.at_measure(position as u32)).flatten().unwrap_or(previous);
            if bpm != previous {
                changes.push((time_us, bpm));
            }
            points.push(Point { position, time_us, bpm });
        }
        Self { points, changes }
    }

    pub fn time_at(&self, position: f64) -> i64 {
        let after = self.points.partition_point(|point| point.position <= position);
        self.points[..after].last().map_or(0, |point| point.time_at(position))
    }
}
