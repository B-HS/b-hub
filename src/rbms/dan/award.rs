//! Giving players the dans that their runs have earned.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, MySqlPool, QueryBuilder, types::Json};

use super::{
    CourseDan,
    eligibility::{DanCourse, Earned, judge},
};
use crate::{
    error::retry_locked,
    rbms::{
        Rbms,
        course::{
            CourseRun, StoredStage,
            catalog::push_list,
            definition::{CourseChart, canonical_constraints},
            play::{ClearLamp, GaugeType},
            stored_flags, stored_ranked_without_assist,
        },
        error::Result,
    },
};

/// How many stored runs are read at once.
const PAGE_SIZE: usize = 500;

/// What judging stored runs again has led to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AwardTotals {
    pub scanned: usize,
    pub eligible: usize,
    pub awarded: usize,
    pub eligible_assisted: usize,
    pub awarded_assisted: usize,
    /// Those of the assisted ones that are only taken to have been ranked otherwise, because they are too old to say so.
    pub assisted_legacy: usize,
}

#[derive(FromRow)]
struct RunRow {
    id: String,
    account_id: String,
    course_hash: String,
    clear: i8,
    ranked: bool,
    scratch_auto: bool,
    gauge: Option<i8>,
    course_gauge: Option<String>,
    gauge_value: f32,
    stages: Json<Vec<StoredStage>>,
    played_at: i64,
    extra: Option<Value>,
}

impl From<RunRow> for CourseRun {
    fn from(row: RunRow) -> Self {
        Self {
            id: row.id,
            account_id: Some(row.account_id),
            course_hash: row.course_hash,
            clear: ClearLamp::from_id(row.clear),
            is_ranked: row.ranked,
            is_scratch_auto: row.scratch_auto,
            flags: stored_flags(row.extra.as_ref()),
            is_ranked_without_assist: stored_ranked_without_assist(row.extra.as_ref()),
            gauge: row.gauge.map(GaugeType::from_id),
            course_gauge: row.course_gauge,
            gauge_value: row.gauge_value.into(),
            stages: Some(row.stages.0),
            played_at: row.played_at,
        }
    }
}

/// Reads a course if it earns a dan of a system that this server knows.
async fn find_course(database: &MySqlPool, course_hash: &str) -> sqlx::Result<Option<DanCourse>> {
    let row = sqlx::query!(
        "SELECT dan.`system`, dan.label, dan.`rank`, course.`constraint`
         FROM rbms_dan_course dan LEFT JOIN rbms_course course ON course.course_hash = dan.course_hash WHERE dan.course_hash = ?",
        course_hash
    );
    let Some(row) = row.fetch_optional(database).await? else {
        return Ok(None);
    };
    let Ok(system) = row.system.parse() else {
        return Ok(None);
    };
    let charts = sqlx::query!(
        "SELECT md5, chart_sha256 FROM rbms_course_chart WHERE course_hash = ? ORDER BY position",
        course_hash
    );
    let charts = charts.fetch_all(database).await?.into_iter().map(|chart| CourseChart {
        md5: chart.md5,
        sha256: chart.chart_sha256,
        title: String::new(),
    });
    let names: Vec<String> = row
        .constraint
        .and_then(|names| serde_json::from_value(names).ok())
        .unwrap_or_default();
    Ok(Some(DanCourse {
        dan: Some(CourseDan {
            system,
            label: row.label,
            rank: row.rank,
        }),
        constraint: canonical_constraints(names.iter().map(String::as_str)),
        charts: charts.collect(),
    }))
}

/// Gives somebody a dan. Whoever has it already keeps the one of the earlier run. Returns whether it is new.
async fn give(database: &MySqlPool, run: &CourseRun, earned: &Earned<'_>) -> sqlx::Result<bool> {
    let given = sqlx::query!(
        "INSERT IGNORE INTO rbms_user_dan
             (account_id, `system`, label, assisted, `rank`, course_hash, course_score_id, course_gauge, gauge, acquired_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        earned.account_id,
        <&str>::from(earned.dan.system),
        earned.dan.label,
        earned.is_assisted,
        earned.dan.rank,
        run.course_hash,
        run.id,
        earned.course_gauge,
        earned.gauge.id(),
        run.played_at
    );
    Ok(given.execute(database).await?.rows_affected() > 0)
}

/// Every course that earns a dan.
pub async fn all_dan_courses(database: &MySqlPool) -> Result<Vec<String>> {
    let hashes = sqlx::query_scalar!("SELECT course_hash FROM rbms_dan_course");
    Ok(hashes.fetch_all(database).await?)
}

/// Judges the stored runs on courses again, the oldest one first, for courses that did not earn a dan when they were played. Only counts
/// them if `is_check` is set. Runs that do not tell how their charts were played, or whose player is gone, are not read.
pub async fn award_for_courses(database: &MySqlPool, course_hashes: &[String], is_check: bool) -> Result<AwardTotals> {
    let mut courses = HashMap::new();
    for hash in course_hashes {
        if let Some(course) = find_course(database, hash).await? {
            courses.insert(hash.as_str(), course);
        }
    }
    let mut totals = AwardTotals::default();
    if courses.is_empty() {
        return Ok(totals);
    }
    let mut last: Option<(i64, String)> = None;
    loop {
        let mut query = QueryBuilder::new(
            "SELECT score.id, account.id AS account_id, score.course_hash, score.clear, score.ranked, score.scratch_auto, score.gauge,
                    score.course_gauge, score.gauge_value, score.stages, score.played_at, score.extra
             FROM rbms_course_score score JOIN rbms_account account ON account.id = score.account_id
             WHERE score.stages IS NOT NULL AND score.course_hash",
        );
        push_list(&mut query, courses.keys().copied());
        if let Some((played_at, id)) = last {
            query.push(" AND (score.played_at, score.id) > (").push_bind(played_at);
            query.push(", ").push_bind(id).push(")");
        }
        query
            .push(" ORDER BY score.played_at, score.id LIMIT ")
            .push_bind(i64::try_from(PAGE_SIZE).unwrap_or(i64::MAX));
        let runs: Vec<RunRow> = query.build_query_as().fetch_all(database).await?;
        let is_last_page = runs.len() < PAGE_SIZE;
        last = runs.last().map(|run| (run.played_at, run.id.clone()));
        for run in runs.into_iter().map(CourseRun::from) {
            totals.scanned += 1;
            let Some(Ok(earned)) = courses.get(run.course_hash.as_str()).map(|course| judge(&run, course)) else {
                continue;
            };
            let is_new = !is_check && retry_locked(|| give(database, &run, &earned)).await?;
            if earned.is_assisted {
                totals.eligible_assisted += 1;
                totals.awarded_assisted += usize::from(is_new);
                totals.assisted_legacy += usize::from(!run.is_ranked && run.is_ranked_without_assist.is_none());
            } else {
                totals.eligible += 1;
                totals.awarded += usize::from(is_new);
            }
        }
        if is_last_page {
            return Ok(totals);
        }
    }
}

impl Rbms {
    /// Gives the player of a run the dan that it has earned, if any.
    pub async fn award_dan(&self, run: &CourseRun) -> Result<()> {
        let database = &self.services.database;
        if let Some(course) = find_course(database, &run.course_hash).await?
            && let Ok(earned) = judge(run, &course)
        {
            retry_locked(|| give(database, run, &earned)).await?;
        }
        Ok(())
    }
}
