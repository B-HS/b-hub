use serde::Serialize;

use super::{
    bms::{LANE_CHANNELS, LANE_COUNT, LONG_CHANNELS, Line, RANK, WrittenChart, total},
    spec::Spec,
    timing::{Tempo, Timeline},
};

/// The version of the reader in the game that these documents follow.
const PARSER_VERSION: u32 = 5;
const NORMAL: u8 = 0;
const LONG_HEAD: u8 = 1;
const LONG_END: u8 = 2;

/// The columns of the notes, ordered by time and lane.
#[derive(Debug, Default, Serialize)]
pub struct PatternNotes {
    pub time_us: Vec<i64>,
    pub lane: Vec<usize>,
    pub kind: Vec<u8>,
    /// The place in measures.
    pub section: Vec<f64>,
}

#[derive(Debug, Serialize)]
pub struct TempoPoint {
    pub t_us: i64,
    pub bpm: f64,
    pub stop_us: i64,
    pub scroll: f64,
}

/// What the game reads from a chart.
#[derive(Debug, Serialize)]
pub struct PatternDocument {
    pub format: &'static str,
    pub version: u32,
    pub parser_version: u32,
    pub md5: String,
    pub sha256: String,
    pub mode: &'static str,
    pub declared_ln: Option<&'static str>,
    pub has_undefined_ln: bool,
    pub uses_control_flow: bool,
    pub init_bpm: u32,
    pub total: u32,
    pub rank: u32,
    pub play_level: u32,
    pub playable_notes: usize,
    pub notes: PatternNotes,
    pub tempo: Vec<TempoPoint>,
}

impl PatternDocument {
    pub fn new(spec: &Spec, chart: &WrittenChart) -> Self {
        let tempo = Tempo::new(spec.base_bpm, spec.sections.iter().map(|section| &section.plan));
        let timeline = Timeline::new(&chart.lines, &tempo);
        let place = |lane, kind, position| (timeline.time_at(position), lane, kind, position);
        let mut placed = Vec::new();
        for lane in 0..LANE_COUNT {
            let normals = positions(&chart.lines, LANE_CHANNELS[lane]);
            placed.extend(normals.map(|position| place(lane, NORMAL, position)));
            let longs = positions(&chart.lines, LONG_CHANNELS[lane]).zip([LONG_HEAD, LONG_END].into_iter().cycle());
            placed.extend(longs.map(|(position, kind)| place(lane, kind, position)));
        }
        placed.sort_by_key(|(time_us, lane, ..)| (*time_us, *lane));

        let mut notes = PatternNotes::default();
        for (time_us, lane, kind, position) in placed {
            notes.time_us.push(time_us);
            notes.lane.push(lane);
            notes.kind.push(kind);
            notes.section.push(position);
        }
        let playable_notes = notes.kind.iter().filter(|kind| **kind != LONG_END).count();
        Self {
            format: "rbms-chart-pattern",
            version: 1,
            parser_version: PARSER_VERSION,
            md5: chart.md5.clone(),
            sha256: chart.sha256.clone(),
            mode: "BEAT_7K",
            declared_ln: notes.kind.contains(&LONG_HEAD).then_some("ln"),
            has_undefined_ln: false,
            uses_control_flow: false,
            init_bpm: spec.base_bpm,
            total: total(playable_notes),
            rank: RANK,
            play_level: spec.play_level,
            playable_notes,
            notes,
            tempo: timeline
                .changes
                .iter()
                .map(|(t_us, bpm)| TempoPoint {
                    t_us: *t_us,
                    bpm: *bpm,
                    stop_us: 0,
                    scroll: 1.0,
                })
                .collect(),
        }
    }
}

/// Lists the objects of a channel. The lines are in the order of their measures.
fn positions(lines: &[Line], channel: &str) -> impl Iterator<Item = f64> {
    lines.iter().filter(move |line| line.channel == channel).flat_map(Line::positions)
}
