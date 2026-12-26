use super::bms::LANE_COUNT;

#[derive(Clone, Copy)]
pub struct LaidNote {
    pub tick: u32,
    pub lane: usize,
    /// Where a long note ends.
    pub end_tick: Option<u32>,
}

impl LaidNote {
    fn last_tick(self) -> u32 {
        self.end_tick.unwrap_or(self.tick)
    }
}

/// The notes laid so far. A lane has one note at a tick, and none within a long note.
#[derive(Default)]
pub struct Board {
    /// In the order in which they were laid.
    pub notes: Vec<LaidNote>,
    /// The first and last tick of each note.
    spans: [Vec<(u32, u32)>; LANE_COUNT],
}

impl Board {
    pub fn is_free(&self, lane: usize, from: u32, to: u32) -> bool {
        self.spans[lane].iter().all(|(first, last)| *last < from || *first > to)
    }

    pub fn lay(&mut self, note: LaidNote) {
        self.spans[note.lane].push((note.tick, note.last_tick()));
        self.notes.push(note);
    }

    /// Turns a note into a long one.
    pub fn lengthen(&mut self, index: usize, end_tick: u32) {
        let note = &mut self.notes[index];
        for span in &mut self.spans[note.lane] {
            if *span == (note.tick, note.tick) {
                span.1 = end_tick;
            }
        }
        note.end_tick = Some(end_tick);
    }
}

impl FromIterator<LaidNote> for Board {
    fn from_iter<T: IntoIterator<Item = LaidNote>>(notes: T) -> Self {
        let mut board = Self::default();
        for note in notes {
            board.lay(note);
        }
        board
    }
}
