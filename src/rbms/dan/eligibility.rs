//! Whether a run on a course earns its dan.

use crate::rbms::course::{
    CourseRun, StoredStage,
    definition::{CourseChart, CourseDan, long_note_type},
    play::{ClearLamp, GaugeType, RandomOption, ScoreFlag},
};

/// Why a run earns no dan. Nobody is told, but the first reason that applies is always the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Ineligible {
    NotADanCourse,
    Guest,
    Unranked,
    NotCleared,
    /// The game was too old to tell how the charts were played.
    NoStageFacts,
    NotACourseGauge,
    StageCount,
    ChartMismatch,
    RandomNotAllowed,
    LnModeMismatch,
}

/// A course that can earn a dan, with what it asks for.
#[derive(Clone, Debug)]
pub struct DanCourse {
    pub dan: Option<CourseDan>,
    pub constraint: Vec<&'static str>,
    pub charts: Vec<CourseChart>,
}

/// A dan that a run has earned.
#[derive(Clone, Copy, Debug)]
pub struct Earned<'a> {
    pub account_id: &'a str,
    pub dan: &'a CourseDan,
    /// Whether the player had help. A run earns either kind, and never both.
    pub is_assisted: bool,
    pub course_gauge: &'a str,
    pub gauge: GaugeType,
}

/// The ways of shuffling the notes that a course allows, if it limits them.
fn allowed_randoms(constraint: &[&str]) -> Option<&'static [RandomOption]> {
    if constraint.contains(&"grade") {
        Some(&[RandomOption::Off])
    } else if constraint.contains(&"grade_mirror") {
        Some(&[RandomOption::Off, RandomOption::Mirror])
    } else {
        None
    }
}

fn is_same_chart(stage: &StoredStage, chart: &CourseChart) -> bool {
    let is_same = |played: &str, listed: &str| played.to_lowercase() == listed.to_lowercase();
    if chart.md5.is_empty() {
        !chart.sha256.is_empty() && is_same(&stage.sha256, &chart.sha256)
    } else {
        is_same(&stage.md5, &chart.md5)
    }
}

/// Older runs do not say so. They count as if nothing but the assistance had kept them from being ranked, unless a flag tells otherwise.
fn is_ranked_without_assist(run: &CourseRun) -> bool {
    run.is_ranked_without_assist
        .unwrap_or_else(|| !run.flags.iter().any(|flag| *flag != ScoreFlag::Assist && flag.blocks_rank()))
}

/// Compares a run with what its course asks for. How the gauge is worked out does not matter, and neither do the conditions on the speed
/// and the judgements, which the game does not report.
pub fn judge<'a>(run: &'a CourseRun, course: &'a DanCourse) -> Result<Earned<'a>, Ineligible> {
    let has_assist_flag = run.flags.contains(&ScoreFlag::Assist);
    let dan = course.dan.as_ref().ok_or(Ineligible::NotADanCourse)?;
    let account_id = run.account_id.as_deref().ok_or(Ineligible::Guest)?;
    let is_kept_out = !has_assist_flag || !is_ranked_without_assist(run);
    if !run.is_ranked && is_kept_out {
        return Err(Ineligible::Unranked);
    }
    if run.clear < ClearLamp::AssistEasy || run.gauge_value <= 0.0 {
        return Err(Ineligible::NotCleared);
    }
    let (Some(stages), Some(course_gauge), Some(gauge)) = (&run.stages, &run.course_gauge, run.gauge) else {
        return Err(Ineligible::NoStageFacts);
    };
    if !gauge.is_of_course() || !stages.iter().all(|stage| stage.play.gauge.is_of_course()) {
        return Err(Ineligible::NotACourseGauge);
    }
    if stages.len() != course.charts.len() {
        return Err(Ineligible::StageCount);
    }
    if !stages.iter().zip(&course.charts).all(|(stage, chart)| is_same_chart(stage, chart)) {
        return Err(Ineligible::ChartMismatch);
    }
    if allowed_randoms(&course.constraint).is_some_and(|allowed| stages.iter().any(|stage| !allowed.contains(&stage.play.random))) {
        return Err(Ineligible::RandomNotAllowed);
    }
    if long_note_type(&course.constraint).is_some_and(|required| stages.iter().any(|stage| stage.play.lntype != i64::from(required))) {
        return Err(Ineligible::LnModeMismatch);
    }
    let has_scratch_auto = run.is_scratch_auto || run.flags.contains(&ScoreFlag::ScratchAuto);
    Ok(Earned {
        account_id,
        dan,
        is_assisted: has_scratch_auto || run.clear < ClearLamp::Easy || has_assist_flag,
        course_gauge,
        gauge,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::{golden, rbms::course::definition::canonical_constraints};

    fn read_run(run: &Value) -> CourseRun {
        CourseRun {
            id: String::new(),
            account_id: run["userId"].as_str().map(str::to_owned),
            course_hash: String::new(),
            clear: ClearLamp::from_id(i8::try_from(run["clear"].as_i64().unwrap()).unwrap()),
            is_ranked: run["ranked"].as_bool().unwrap(),
            is_scratch_auto: run["scratchAuto"].as_bool().unwrap(),
            flags: run["flags"]
                .as_array()
                .unwrap()
                .iter()
                .map(|flag| flag.as_str().unwrap().parse().unwrap())
                .collect(),
            is_ranked_without_assist: run["rankedWithoutAssist"].as_bool(),
            gauge: run["gauge"].as_i64().map(|gauge| GaugeType::from_id(i8::try_from(gauge).unwrap())),
            course_gauge: run["courseGauge"].as_str().map(str::to_owned),
            gauge_value: run["gaugeValue"].as_f64().unwrap(),
            stages: serde_json::from_value(run["stages"].clone()).unwrap(),
            played_at: 0,
        }
    }

    #[test]
    fn judges_runs_like_the_original() {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/dan-eligibility.json")) {
            let (run, course) = (read_run(&input["run"]), &input["course"]);
            let constraint = course["constraint"].as_array().unwrap().iter().map(|token| token.as_str().unwrap());
            let charts = course["charts"].as_array().unwrap().iter().map(|chart| CourseChart {
                md5: text(&chart["md5"]),
                sha256: text(&chart["sha256"]),
                title: String::new(),
            });
            let course = DanCourse {
                dan: (!course["dan"].is_null()).then(|| CourseDan {
                    system: text(&course["dan"]["system"]).parse().unwrap(),
                    label: text(&course["dan"]["label"]),
                    rank: 1,
                }),
                constraint: canonical_constraints(constraint),
                charts: charts.collect(),
            };
            let verdict = match judge(&run, &course) {
                Ok(earned) => json!({ "assisted": earned.is_assisted, "courseGauge": earned.course_gauge, "gauge": earned.gauge.id() }),
                Err(reason) => json!({ "reason": <&str>::from(reason) }),
            };
            assert_eq!(verdict, output, "{input}");
        }
    }
}
