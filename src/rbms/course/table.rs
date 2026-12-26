//! Courses that difficulty tables list in their headers.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use super::definition::{
    Course, CourseChart, CourseDefinition, CourseGroup, CourseSource, SourceKind, Trophy, canonical_constraints, course_hash,
    long_note_type,
};
use crate::{javascript::number, rbms::dan::DanSystem};

const DEFAULT_NAME: &str = "No Course Title";
const MAX_TEXT_LENGTH: usize = 255;
const MD5_LENGTH: usize = 32;
const SHA256_LENGTH: usize = 64;
/// A medal has to ask for less than all points.
const MAX_SCORE_RATE: f64 = 100.0;

/// A difficulty table of another site, and the copy of it that the courses are read from.
#[derive(Clone, Copy, Debug)]
pub struct TableSource<'a> {
    pub id: &'a str,
    /// The name that the group of the courses gets.
    pub name: &'a str,
    pub source_name: &'a str,
    pub maker: &'a str,
    pub page_url: &'a str,
    pub header_url: &'a str,
    pub data_url: &'a str,
    pub header_sha256: &'a str,
    pub data_sha256: &'a str,
    pub fetched_at: i64,
    pub keys: i32,
    pub position: i32,
}

/// Reads the `course` field of a header like the game does, so that both give a course the same id. What cannot be read, or stored, is
/// left out. The titles are those of the entries of the table by their MD5, for charts that the course gives none.
pub fn read_table<'a>(
    source: &TableSource,
    header_course: Option<&Value>,
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> CourseDefinition {
    let mut titles = HashMap::new();
    for (md5, title) in entries {
        titles.entry(md5.to_ascii_lowercase()).or_insert(title);
    }
    let mut known = HashSet::new();
    let mut courses = Vec::new();
    for entry in header_course.map_or_default(listed) {
        if let Some(mut course) = entry.as_object().and_then(|entry| read_course(entry, &titles))
            && known.insert(course.course_hash.clone())
        {
            course.dan = DanSystem::dan_of(source.id, &course.name, courses.len());
            courses.push(course);
        }
    }
    let detail = [("data_url", source.data_url), ("data_sha256", source.data_sha256)];
    CourseDefinition {
        source: CourseSource {
            id: source.id.to_owned(),
            kind: SourceKind::Table,
            name: source.source_name.to_owned(),
            maker: source.maker.to_owned(),
            page_url: source.page_url.to_owned(),
            file_url: source.header_url.to_owned(),
            retrieved_at: source.fetched_at,
            file_sha256: source.header_sha256.to_owned(),
            detail: detail.map(|(name, value)| (name.to_owned(), value.into())).into_iter().collect(),
        },
        groups: vec![CourseGroup {
            id: source.id.to_owned(),
            name: source.name.to_owned(),
            keys: source.keys,
            position: source.position,
            courses,
        }],
    }
}

/// The courses, which can be in groups, in a plain list or alone.
fn listed(header_course: &Value) -> Vec<&Value> {
    let Value::Array(items) = header_course else {
        return vec![header_course];
    };
    let entries = items.iter().flat_map(|item| match item {
        Value::Array(group) => group.iter().collect(),
        _ => vec![item],
    });
    entries.collect()
}

/// Something else is written where a text, a number or a list belongs.
struct Unreadable;

/// Reads a field that may be missing.
fn field<T>(entry: &Map<String, Value>, name: &str, read: impl Fn(&Value) -> Option<T>) -> Result<Option<T>, Unreadable> {
    entry.get(name).map(|value| read(value).ok_or(Unreadable)).transpose()
}

fn list<T>(entry: &Map<String, Value>, name: &str, read: impl Fn(&Value) -> Option<T>) -> Result<Option<Vec<T>>, Unreadable> {
    field(entry, name, |value| value.as_array()?.iter().map(&read).collect())
}

fn text(entry: &Map<String, Value>, name: &str) -> Option<String> {
    field(entry, name, read_text).ok().map(Option::unwrap_or_default)
}

fn number(entry: &Map<String, Value>, name: &str) -> Option<f64> {
    field(entry, name, Value::as_f64).ok().map(Option::unwrap_or_default)
}

fn read_chart(value: &Value) -> Option<CourseChart> {
    let chart = value.as_object()?;
    Some(CourseChart {
        md5: text(chart, "md5")?,
        sha256: text(chart, "sha256")?,
        title: text(chart, "title")?,
    })
}

fn read_trophy(value: &Value) -> Option<Trophy> {
    let trophy = value.as_object()?;
    Some(Trophy {
        name: text(trophy, "name")?,
        smissrate: number(trophy, "missrate")?,
        scorerate: number(trophy, "scorerate")?,
    })
}

fn read_text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// Hashes that are next to each other instead of in charts. Some tables have a single one without a list.
fn hashes(value: Option<&Value>) -> Vec<String> {
    let read = |value: &Value| match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.as_f64().map_or_default(number::to_string),
        _ => String::new(),
    };
    match value {
        None => Vec::new(),
        Some(Value::Array(items)) => items.iter().map(read).collect(),
        Some(value) => vec![read(value)],
    }
}

fn is_hash(text: &str, length: usize) -> bool {
    text.is_empty() || text.len() == length && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_storable(chart: &CourseChart) -> bool {
    !(chart.md5.is_empty() && chart.sha256.is_empty()) && is_hash(&chart.md5, MD5_LENGTH) && is_hash(&chart.sha256, SHA256_LENGTH)
}

fn read_course(entry: &Map<String, Value>, titles: &HashMap<String, &str>) -> Option<Course> {
    let name = text(entry, "name")?;
    let [charts, hash, song] = ["charts", "hash", "song"].map(|name| list(entry, name, read_chart));
    let [constraint, constraints] = ["constraint", "constraints"].map(|name| list(entry, name, read_text));
    let [trophy, trophies] = ["trophy", "trophies"].map(|name| list(entry, name, read_trophy));
    let (charts, hash, song, constraint, constraints, trophy, trophies) = (
        charts.ok()?,
        hash.ok()?,
        song.ok()?,
        constraint.ok()?,
        constraints.ok()?,
        trophy.ok()?,
        trophies.ok()?,
    );

    let mut charts = charts.or(hash).or(song).unwrap_or_default();
    if charts.is_empty() {
        let (mut md5s, mut sha256s) = (hashes(entry.get("md5")), hashes(entry.get("sha256")));
        let count = md5s.len().max(sha256s.len());
        md5s.resize(count, String::new());
        sha256s.resize(count, String::new());
        let pairs = md5s.into_iter().zip(sha256s);
        charts.extend(pairs.map(|(md5, sha256)| CourseChart {
            md5,
            sha256,
            title: String::new(),
        }));
    }
    for chart in &mut charts {
        chart.md5.make_ascii_lowercase();
        chart.sha256.make_ascii_lowercase();
        if chart.title.is_empty() {
            chart.title = titles.get(&chart.md5).copied().unwrap_or_default().to_owned();
        }
        chart.title = chart.title.chars().take(MAX_TEXT_LENGTH).collect();
    }
    if charts.is_empty() || !charts.iter().all(is_storable) {
        return None;
    }

    let name = if name.is_empty() { DEFAULT_NAME.to_owned() } else { name };
    if name.chars().count() > MAX_TEXT_LENGTH {
        return None;
    }
    let constraint = canonical_constraints(constraint.or(constraints).unwrap_or_default().iter().map(String::as_str));
    let is_medal = |trophy: &Trophy| !trophy.name.is_empty() && trophy.smissrate > 0.0 && trophy.scorerate < MAX_SCORE_RATE;
    let trophy = trophy.or(trophies).unwrap_or_default().into_iter().filter(is_medal).collect();
    Some(Course {
        course_hash: course_hash(&name, &charts),
        name,
        lntype: long_note_type(&constraint).unwrap_or_default(),
        constraint,
        trophy,
        charts,
        dan: None,
    })
}
