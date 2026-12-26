use std::{collections::BTreeMap, fmt::Write};

use md5::Md5;
use sha2::{Digest, Sha256};

use super::{
    spec::Spec,
    timing::{MEASURE_TICKS, Tempo},
};
use crate::javascript::number::{round, to_string};

pub const LANE_COUNT: usize = 8;
pub const SCRATCH_LANE: usize = 7;
pub const LANE_CHANNELS: [&str; LANE_COUNT] = ["11", "12", "13", "14", "15", "18", "19", "16"];
pub const LONG_CHANNELS: [&str; LANE_COUNT] = ["51", "52", "53", "54", "55", "58", "59", "56"];
pub const RANK: u32 = 2;
pub const HIT_FILE: &str = "hit.wav";
pub const COUNT_FILE: &str = "count.wav";

const SOUND_CHANNEL: &str = "01";
const TEMPO_CHANNEL: &str = "08";
const COUNT_IN_CLICKS: usize = 4;
const MIN_TOTAL: f64 = 160.0;

/// Two digits in base 36.
type Token = [char; 2];
const EMPTY: Token = ['0', '0'];
const HIT: Token = ['0', '1'];
const COUNT: Token = ['0', '2'];

fn token(number: usize) -> Token {
    let digit = |number: usize| char::from_digit(number as u32 % 36, 36).unwrap_or('0').to_ascii_uppercase();
    [digit(number / 36), digit(number)]
}

/// Notes at one tick and in one lane are in this order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum NoteKind {
    Normal,
    LongHead,
    LongEnd,
}

/// A note of a chart. Lanes 0 to 6 are the keys and 7 is the scratch.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Note {
    pub tick: u32,
    pub lane: usize,
    pub kind: NoteKind,
}

/// A line of a chart, whose tokens divide the measure evenly.
pub struct Line {
    pub measure: u32,
    pub channel: &'static str,
    tokens: Vec<Token>,
}

impl Line {
    /// Lists where the objects are, counted in measures.
    pub fn positions(&self) -> impl Iterator<Item = f64> {
        let objects = self.tokens.iter().enumerate().filter(|(_, token)| **token != EMPTY);
        objects.map(|(index, _)| f64::from(self.measure) + index as f64 / self.tokens.len() as f64)
    }
}

/// Writes the count-in, the changes of the tempo and the notes, in the order of measures and channels. A line has no more tokens than
/// its notes need.
pub fn write_lines(tempo: &Tempo, notes: &[Note]) -> Vec<Line> {
    let mut places: BTreeMap<_, Vec<u32>> = BTreeMap::new();
    for note in notes {
        let channels = if note.kind == NoteKind::Normal {
            LANE_CHANNELS
        } else {
            LONG_CHANNELS
        };
        let line = places.entry((note.tick / MEASURE_TICKS, channels[note.lane])).or_default();
        line.push(note.tick % MEASURE_TICKS);
    }
    let mut lines: BTreeMap<_, _> = places
        .into_iter()
        .map(|(line, ticks)| {
            let step = ticks.iter().copied().fold(MEASURE_TICKS, greatest_common_divisor);
            let mut tokens = vec![EMPTY; (MEASURE_TICKS / step) as usize];
            for tick in ticks {
                tokens[(tick / step) as usize] = HIT;
            }
            (line, tokens)
        })
        .collect();
    lines.insert((0, SOUND_CHANNEL), vec![COUNT; COUNT_IN_CLICKS]);
    for (measure, bpm) in &tempo.changes {
        let number = tempo.definitions.iter().take_while(|defined| *defined <= bpm).count();
        lines.insert((*measure, TEMPO_CHANNEL), vec![token(number)]);
    }
    lines
        .into_iter()
        .map(|((measure, channel), tokens)| Line { measure, channel, tokens })
        .collect()
}

fn greatest_common_divisor(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { greatest_common_divisor(b, a % b) }
}

/// How much a chart fills the gauge, which grows with its notes.
pub fn total(playable_notes: usize) -> u32 {
    let notes = playable_notes as f64;
    round((7.605 * notes) / (0.01 * notes + 6.5)).max(MIN_TOTAL) as u32
}

/// A chart as the game reads it. The hashes are those of the bytes.
pub struct WrittenChart {
    pub bytes: Vec<u8>,
    pub lines: Vec<Line>,
    pub md5: String,
    pub sha256: String,
}

pub fn write_chart(spec: &Spec, notes: &[Note]) -> WrittenChart {
    let tempo = Tempo::new(spec.base_bpm, spec.sections.iter().map(|section| &section.plan));
    let lines = write_lines(&tempo, notes);
    // The end of a long note does not count.
    let playable_notes = notes.iter().filter(|note| note.kind != NoteKind::LongEnd).count();
    let mut text = format!(
        "#PLAYER 1\n#GENRE R-BMS TRAINING\n#TITLE {}\n#SUBTITLE {}\n#ARTIST R-BMS\n#BPM {}\n#PLAYLEVEL {}\n#RANK {RANK}\n#TOTAL {}\n\
         #LNMODE 1\n#WAV01 {HIT_FILE}\n#WAV02 {COUNT_FILE}\n",
        spec.title,
        spec.subtitle,
        spec.base_bpm,
        spec.play_level,
        total(playable_notes),
    );
    let definitions = tempo.definitions.iter().zip(1..).map(|(bpm, number)| {
        let id = String::from_iter(token(number));
        format!("#BPM{id} {}\n", to_string(*bpm))
    });
    text.extend(definitions);
    for line in &lines {
        write!(text, "#{:03}{}:", line.measure, line.channel).expect("writing to a text does not fail");
        text.extend(line.tokens.iter().flatten());
        text.push('\n');
    }
    let bytes = text.into_bytes();
    WrittenChart {
        lines,
        md5: hex::encode(Md5::digest(&bytes)),
        sha256: hex::encode(Sha256::digest(&bytes)),
        bytes,
    }
}
