const INCREMENT: u32 = 0x6d2b_79f5;
/// Keeps the sections apart, so that a change to one leaves the others as they were.
const SECTION_STRIDE: u32 = 0x9e37_79b1;
const RANGE: f64 = 4_294_967_296.0;

/// The mulberry32 generator. How often it is asked, and in which order, decides what a chart looks like.
pub struct Random {
    state: u32,
}

impl Random {
    pub fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    pub fn of_section(seed: u32, index: u32) -> Self {
        Self::new(seed ^ index.wrapping_mul(SECTION_STRIDE))
    }

    /// Draws a number from 0 up to, but not including, 1.
    pub fn draw(&mut self) -> f64 {
        self.state = self.state.wrapping_add(INCREMENT);
        let mut mixed = (self.state ^ (self.state >> 15)).wrapping_mul(self.state | 1);
        mixed ^= mixed.wrapping_add((mixed ^ (mixed >> 7)).wrapping_mul(mixed | 0x3d));
        f64::from(mixed ^ (mixed >> 14)) / RANGE
    }

    pub fn index(&mut self, count: usize) -> usize {
        ((self.draw() * count as f64).floor() as usize).min(count - 1)
    }

    /// Draws one of the items, of which there must be at least one.
    pub fn item<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.index(items.len())]
    }

    /// Draws so many different items in a random order, or all of them if there are fewer.
    pub fn take(&mut self, mut items: Vec<usize>, count: usize) -> Vec<usize> {
        let count = count.min(items.len());
        (0..count).map(|_| items.remove(self.index(items.len()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::golden;

    #[test]
    fn draws_what_the_original_drew() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/training-random.json")) {
            let read = |name: &str| u32::try_from(input[name].as_u64().unwrap()).unwrap();
            let mut random = Random::of_section(read("seed"), read("index"));
            let drawn: Vec<_> = (0..20).map(|_| random.draw()).collect();
            let expected: Vec<_> = output.as_array().unwrap().iter().map(|number| number.as_f64().unwrap()).collect();
            assert_eq!(json!(drawn), json!(expected), "{input}");
        }
    }
}
