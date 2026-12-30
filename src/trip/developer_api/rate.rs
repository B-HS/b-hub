use std::time::Duration;

use crate::{
    rate_limit::{RateLimiter, Usage},
    trip::Trip,
};

const MINUTE: Duration = Duration::from_mins(1);

/// Counts the requests of each token. Those that only read are counted apart from the others.
pub struct ProgramLimits {
    reads: RateLimiter,
    writes: RateLimiter,
}

impl Default for ProgramLimits {
    fn default() -> Self {
        Self {
            reads: RateLimiter::new(60, MINUTE),
            writes: RateLimiter::new(20, MINUTE),
        }
    }
}

impl Trip {
    pub fn count_program_request(&self, token_id: &str, is_reading: bool) -> Usage {
        let ProgramLimits { reads, writes } = &*self.programs;
        if is_reading { reads } else { writes }.count(token_id)
    }

    /// Begins to count anew, as after a minute.
    #[cfg(test)]
    pub fn forget_program_requests(&self) {
        self.programs.reads.forget();
        self.programs.writes.forget();
    }
}
