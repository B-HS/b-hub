//! Which courses there are, where they come from, and which of them earn a dan.

use std::collections::HashSet;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::rbms::{
    dan::DanSystem,
    error::{RbmsError, Result},
    number::serialize_plain,
};

const GENOSIDE_2018: &str = include_str!("../../../assets/rbms/courses/genoside-2018/courses.json");
const GENOSIDE_2018_ID: &str = "genoside-2018";
const GENOSIDE_2018_NAME: &str = "GENOSIDE 2018 段位認定";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, strum::EnumString, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum SourceKind {
    /// Comes with the server.
    Bundled,
    /// Comes with a difficulty table of another site.
    Table,
}

/// Where courses come from.
#[derive(Clone, Debug, Serialize)]
pub struct CourseSource {
    pub id: String,
    pub kind: SourceKind,
    pub name: String,
    pub maker: String,
    pub page_url: String,
    pub file_url: String,
    pub retrieved_at: i64,
    pub file_sha256: String,
    pub detail: Map<String, Value>,
}

/// The dan that a course earns, and its place among those of the same system.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CourseDan {
    pub system: DanSystem,
    pub label: String,
    pub rank: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CourseChart {
    pub md5: String,
    pub sha256: String,
    pub title: String,
}

/// What a medal takes: at least so many of the points, and at most so many mistakes, both in percent.
#[derive(Clone, Debug, Serialize)]
pub struct Trophy {
    pub name: String,
    #[serde(serialize_with = "serialize_plain")]
    pub scorerate: f64,
    #[serde(serialize_with = "serialize_plain")]
    pub smissrate: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Course {
    pub course_hash: String,
    pub name: String,
    pub lntype: i32,
    pub constraint: Vec<&'static str>,
    pub trophy: Vec<Trophy>,
    pub charts: Vec<CourseChart>,
    pub dan: Option<CourseDan>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CourseGroup {
    pub id: String,
    pub name: String,
    pub keys: i32,
    pub position: i32,
    pub courses: Vec<Course>,
}

/// Every course of a source.
#[derive(Clone, Debug, Serialize)]
pub struct CourseDefinition {
    pub source: CourseSource,
    pub groups: Vec<CourseGroup>,
}

/// A condition of a course: its name in answers, the one that the makers of tables often write, and the group of which only one counts.
struct Constraint {
    token: &'static str,
    other_name: &'static str,
    group: usize,
}

const CONSTRAINT_GROUPS: usize = 5;

const CONSTRAINTS: [Constraint; 14] = [
    Constraint::new("grade", "class", 0),
    Constraint::new("grade_mirror", "mirror", 0),
    Constraint::new("grade_random", "random", 0),
    Constraint::new("no_speed", "no_speed", 1),
    Constraint::new("no_good", "no_good", 2),
    Constraint::new("no_great", "no_great", 2),
    Constraint::new("gauge_lr2", "gauge_lr2", 3),
    Constraint::new("gauge_5k", "gauge_5keys", 3),
    Constraint::new("gauge_7k", "gauge_7keys", 3),
    Constraint::new("gauge_9k", "gauge_9keys", 3),
    Constraint::new("gauge_24k", "gauge_24keys", 3),
    Constraint::new("ln", "ln", 4),
    Constraint::new("cn", "cn", 4),
    Constraint::new("hcn", "hcn", 4),
];

/// The conditions on long notes. The place is the number that the game gives their type.
const LONG_NOTES: [&str; 3] = ["ln", "cn", "hcn"];

impl Constraint {
    const fn new(token: &'static str, other_name: &'static str, group: usize) -> Self {
        Self { token, other_name, group }
    }
}

/// Reads the conditions of a course like the game does. Unknown ones are left out, and so is every one that excludes an earlier one.
pub fn canonical_constraints<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let mut chosen = [None; CONSTRAINT_GROUPS];
    for name in names {
        let is_named = |constraint: &&Constraint| {
            [constraint.token, constraint.other_name]
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known))
        };
        if let Some(constraint) = CONSTRAINTS.iter().find(is_named) {
            chosen[constraint.group].get_or_insert(constraint.token);
        }
    }
    chosen.into_iter().flatten().collect()
}

/// The type of long notes that a course asks for, if it does.
pub fn long_note_type(constraints: &[&str]) -> Option<i32> {
    (0..)
        .zip(LONG_NOTES)
        .find(|(_, token)| constraints.contains(token))
        .map(|(id, _)| id)
}

/// The id of a course, which the game works out on its own. The name counts as it is, down to the last space. A chart counts with its
/// SHA-256 if that is known.
pub fn course_hash(name: &str, charts: &[CourseChart]) -> String {
    let mut hash = Sha256::new();
    hash.update(name);
    hash.update("\n");
    for chart in charts {
        hash.update(if chart.sha256.is_empty() { &chart.md5 } else { &chart.sha256 });
        hash.update("\n");
    }
    hex::encode(hash.finalize())
}

#[derive(Deserialize)]
struct BundledFile {
    source: BundledSource,
    groups: Vec<BundledGroup>,
}

#[derive(Deserialize)]
struct BundledSource {
    maker: String,
    page_url: String,
    file_url: String,
    retrieved_on: NaiveDate,
    file_sha256: String,
    #[serde(flatten)]
    detail: Map<String, Value>,
}

#[derive(Deserialize)]
struct BundledGroup {
    id: String,
    name: String,
    keys: i32,
    courses: Vec<BundledCourse>,
}

#[derive(Deserialize)]
struct BundledCourse {
    course_hash: String,
    name: String,
    charts: Vec<BundledChart>,
    constraint: Vec<String>,
    trophy: Vec<BundledTrophy>,
}

#[derive(Deserialize)]
struct BundledChart {
    md5: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    title: String,
}

#[derive(Deserialize)]
struct BundledTrophy {
    name: String,
    missrate: f64,
    scorerate: f64,
}

/// The courses that come with the server.
pub fn bundled() -> Result<CourseDefinition> {
    read_bundled(GENOSIDE_2018)
}

/// Works the id of every course out again, so that a file that was written with other rules is noticed before anything is stored.
fn read_bundled(file: &str) -> Result<CourseDefinition> {
    let BundledFile { source, groups } =
        serde_json::from_str(file).map_err(|error| RbmsError::internal(format!("the courses cannot be read: {error}")))?;
    let mut known = HashSet::new();
    let mut read_course = |group: &str, index: usize, course: BundledCourse| {
        let charts = course.charts.into_iter().map(|chart| CourseChart {
            md5: chart.md5.to_lowercase(),
            sha256: chart.sha256.to_lowercase(),
            title: chart.title,
        });
        let charts: Vec<_> = charts.collect();
        let hash = course_hash(&course.name, &charts);
        if hash != course.course_hash {
            return Err(RbmsError::internal(format!(
                "{group}[{index}] has another hash than its name and charts"
            )));
        }
        if !known.insert(hash.clone()) {
            return Err(RbmsError::internal(format!("{group}[{index}] is listed twice")));
        }
        let constraint = canonical_constraints(course.constraint.iter().map(String::as_str));
        Ok(Course {
            course_hash: hash,
            lntype: long_note_type(&constraint).unwrap_or_default(),
            constraint,
            trophy: course.trophy.into_iter().map(Trophy::from).collect(),
            charts,
            dan: DanSystem::dan_of(group, &course.name, index),
            name: course.name,
        })
    };
    let groups = groups.into_iter().zip(0..).map(|(group, position)| {
        let courses = group.courses.into_iter().enumerate();
        let courses = courses
            .map(|(index, course)| read_course(&group.id, index, course))
            .collect::<Result<_>>()?;
        Ok(CourseGroup {
            id: group.id,
            name: group.name,
            keys: group.keys,
            position,
            courses,
        })
    });
    Ok(CourseDefinition {
        groups: groups.collect::<Result<_>>()?,
        source: CourseSource {
            id: GENOSIDE_2018_ID.to_owned(),
            kind: SourceKind::Bundled,
            name: GENOSIDE_2018_NAME.to_owned(),
            maker: source.maker,
            page_url: source.page_url,
            file_url: source.file_url,
            retrieved_at: source.retrieved_on.and_time(chrono::NaiveTime::MIN).and_utc().timestamp_millis(),
            file_sha256: source.file_sha256.to_lowercase(),
            detail: source.detail,
        },
    })
}

impl From<BundledTrophy> for Trophy {
    fn from(trophy: BundledTrophy) -> Self {
        Self {
            name: trophy.name,
            scorerate: trophy.scorerate,
            smissrate: trophy.missrate,
        }
    }
}
