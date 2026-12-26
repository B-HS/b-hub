//! Courses, which are charts played in a row, and the results on them.

pub mod catalog;
mod command;
pub mod definition;
pub mod input;
pub mod play;
mod ranking;
mod submit;
#[allow(dead_code, reason = "bundle S3 stores the courses of the tables that it copies")]
pub mod table;
#[cfg(test)]
mod tests;

use serde::Serialize;
use serde_json::{Map, Value};

pub use command::{award_dans_again, store_bundled_courses};
pub use ranking::{RankedRun, RankingQuery};
pub use submit::{CourseRun, Sender, StoredStage, Submitted, stored_flags, stored_ranked_without_assist};

use super::{Rbms, error::Result};
use input::ChartId;

/// A course as the pages read it.
#[derive(Debug, Serialize)]
pub struct CourseMeta {
    course_hash: String,
    name: String,
    lntype: i32,
    charts: Vec<ChartId>,
    constraint: Value,
    trophy: Value,
    extra: Value,
}

impl Rbms {
    pub async fn course(&self, course_hash: &str) -> Result<Option<CourseMeta>> {
        let row = sqlx::query!(
            "SELECT course_hash, name, lntype, `constraint`, trophy, extra FROM rbms_course WHERE course_hash = ?",
            course_hash
        );
        let Some(row) = row.fetch_optional(&self.services.database).await? else {
            return Ok(None);
        };
        let charts = self.course_charts(course_hash).await?.into_iter();
        let or_empty = |value: Option<Value>, empty: Value| value.filter(|value| !value.is_null()).unwrap_or(empty);
        Ok(Some(CourseMeta {
            course_hash: row.course_hash,
            name: row.name,
            lntype: row.lntype,
            charts: charts
                .map(|chart| ChartId {
                    md5: chart.md5,
                    sha256: chart.sha256,
                })
                .collect(),
            constraint: or_empty(row.constraint, Value::Array(Vec::new())),
            trophy: or_empty(row.trophy, Value::Array(Vec::new())),
            extra: or_empty(row.extra, Value::Object(Map::new())),
        }))
    }
}
