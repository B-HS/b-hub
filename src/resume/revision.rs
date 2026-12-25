use std::fmt::{self, Display, Formatter};

use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize, Serializer};

use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// Tells the contents that a resume has had apart. Its title and visibility may change without a new revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    pub id: i32,
    pub updated_at: Timestamp,
}

impl Revision {
    /// The revision that new content gets now. It is always later than this one, even when the clock was set back.
    pub fn next(self) -> Self {
        let earliest = self.updated_at + TimeDelta::milliseconds(1);
        Self {
            updated_at: Timestamp::now().max(earliest),
            ..self
        }
    }
}

impl Display for Revision {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.id, self.updated_at.millis())
    }
}

impl Serialize for Revision {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// Comes with changes to a resume. Those that name a revision are only stored when it is still the current one.
#[derive(Default, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct BasedOn {
    revision: Option<String>,
    #[serde(default)]
    force: bool,
}

impl BasedOn {
    pub fn check(&self, current: Revision) -> Result<()> {
        let is_current = self.revision.as_ref().is_none_or(|revision| *revision == current.to_string());
        if self.force || is_current {
            Ok(())
        } else {
            Err(AppError::ResumeConflict)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn revision(updated_at: &str) -> Revision {
        Revision {
            id: 7,
            updated_at: updated_at.parse().unwrap(),
        }
    }

    #[test]
    fn names_the_resume_and_the_time_of_its_content() {
        let revision = revision("2026-01-02T03:04:05.678Z");
        assert_eq!(revision.to_string(), "7.1767323045678");
        assert_eq!(serde_json::to_string(&revision).unwrap(), r#""7.1767323045678""#);
    }

    #[test]
    fn never_repeats_a_revision() {
        let past = revision("2026-01-02T03:04:05.678Z");
        assert!(past.next().updated_at > past.updated_at);
        let future = revision("2037-01-02T03:04:05.678Z");
        assert_eq!(future.next(), revision("2037-01-02T03:04:05.679Z"));
    }

    #[test]
    fn detects_changes_made_elsewhere() {
        let current = revision("2026-01-02T03:04:05.678Z");
        let is_accepted = |based_on: &str| serde_json::from_str::<BasedOn>(based_on).unwrap().check(current).is_ok();
        for based_on in [
            "{}",
            r#"{"revision":null}"#,
            r#"{"revision":"7.1767323045678"}"#,
            r#"{"revision":"7.1767323045677","force":true}"#,
        ] {
            assert!(is_accepted(based_on), "{based_on}");
        }
        for based_on in [
            r#"{"revision":"7.1767323045677"}"#,
            r#"{"revision":"8.1767323045678"}"#,
            r#"{"revision":"7.1767323045678 "}"#,
            r#"{"revision":"","force":false}"#,
        ] {
            assert!(!is_accepted(based_on), "{based_on}");
        }
    }
}
