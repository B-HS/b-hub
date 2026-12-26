//! Courses, which are charts played in a row, and the results on them. Bundle S4 writes this.

/// The courses that dans are earned with, which the command for storing courses reads.
#[allow(dead_code, reason = "the command that reads this is not written yet")]
pub const GENOSIDE_2018: &str = include_str!("../../assets/rbms/courses/genoside-2018/courses.json");

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn comes_with_the_courses() {
        let courses: Value = serde_json::from_str(GENOSIDE_2018).unwrap();
        assert_eq!(courses["schema"], 1);
    }
}
