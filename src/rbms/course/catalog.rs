//! The courses that the server knows, in the groups of their sources.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::{FromRow, MySql, MySqlPool, QueryBuilder, types::Json};

use super::definition::{Course, CourseChart, CourseDan, CourseDefinition, CourseGroup, CourseSource, SourceKind};
use crate::{
    error::retry_locked,
    javascript::json,
    rbms::{
        Rbms,
        dan::DanSystem,
        error::{RbmsError, Result},
    },
    time::Timestamp,
};

/// What the pages show of a dan.
#[derive(Debug, Serialize)]
pub struct ListedDan {
    pub system: DanSystem,
    pub system_name: &'static str,
    pub label: String,
    pub rank: i32,
}

#[derive(Debug, Serialize)]
pub struct ListedCourse {
    pub course_hash: String,
    pub name: String,
    pub stage_count: i64,
    /// Whether its source still lists it.
    pub active: bool,
    pub dan: Option<ListedDan>,
}

#[derive(Debug, Serialize)]
pub struct ListedGroup {
    pub id: String,
    pub name: String,
    pub keys: i32,
    pub source: CourseSource,
    pub courses: Vec<ListedCourse>,
}

#[derive(Debug, Serialize)]
pub struct Catalog {
    pub groups: Vec<ListedGroup>,
}

#[derive(Debug, Serialize)]
pub struct GroupHead {
    pub id: String,
    pub name: String,
    pub keys: i32,
}

#[derive(Debug, Serialize)]
pub struct Stage {
    pub position: usize,
    pub md5: String,
    pub sha256: String,
    pub title: String,
}

/// A course with everything that the catalog knows about it.
#[derive(Debug, Serialize)]
pub struct CatalogEntry {
    pub course_hash: String,
    pub name: String,
    pub active: bool,
    pub group: GroupHead,
    pub source: CourseSource,
    pub dan: Option<ListedDan>,
    pub charts: Vec<Stage>,
}

/// What storing a group changes, or would change.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupPlan {
    pub id: String,
    pub inserted: usize,
    pub changed: usize,
    pub unchanged: usize,
    pub deactivated: usize,
    pub dan_courses: usize,
    /// The courses that earn a dan from now on, for those who have played them before.
    pub new_dan_hashes: Vec<String>,
}

impl GroupPlan {
    pub const fn has_changes(&self) -> bool {
        self.inserted + self.changed + self.deactivated > 0
    }
}

#[derive(FromRow)]
struct SourceRow {
    source_id: String,
    kind: String,
    source_name: String,
    maker: String,
    page_url: String,
    file_url: String,
    retrieved_at: i64,
    file_sha256: String,
    detail: Option<Value>,
}

impl SourceRow {
    /// Nothing for a kind that a newer server has added.
    fn read(self) -> Option<CourseSource> {
        Some(CourseSource {
            kind: self.kind.parse::<SourceKind>().ok()?,
            id: self.source_id,
            name: self.source_name,
            maker: self.maker,
            page_url: self.page_url,
            file_url: self.file_url,
            retrieved_at: self.retrieved_at,
            file_sha256: self.file_sha256,
            detail: match self.detail {
                Some(Value::Object(detail)) => detail,
                _ => Map::new(),
            },
        })
    }
}

fn read_dan(system: Option<&str>, label: Option<String>, rank: Option<i32>) -> Option<CourseDan> {
    Some(CourseDan {
        system: system?.parse().ok()?,
        label: label?,
        rank: rank?,
    })
}

impl From<CourseDan> for ListedDan {
    fn from(dan: CourseDan) -> Self {
        Self {
            system: dan.system,
            system_name: dan.system.name(),
            label: dan.label,
            rank: dan.rank,
        }
    }
}

impl Rbms {
    /// Every group of courses, in the order of the pages.
    pub async fn course_catalog(&self) -> Result<Catalog> {
        let database = &self.services.database;
        let groups = sqlx::query!(
            "SELECT course_group.id, course_group.name, course_group.`keys`, source.id AS source_id, source.kind, source.name AS source_name,
                    source.maker, source.page_url, source.file_url, source.retrieved_at, source.file_sha256, source.detail
             FROM rbms_course_group course_group JOIN rbms_course_source source ON source.id = course_group.source_id
             ORDER BY course_group.position, course_group.id"
        )
        .fetch_all(database)
        .await?;
        let members = sqlx::query!(
            r#"SELECT member.group_id AS "group_id!", member.course_hash AS "course_hash!", member.active AS "active!: bool", course.name,
                      dan.`system` AS "system?", dan.label AS "label?", dan.`rank` AS "rank?",
                      (SELECT COUNT(*) FROM rbms_course_chart stage WHERE stage.course_hash = member.course_hash) AS "stage_count!"
               FROM rbms_course_group_member member JOIN rbms_course course ON course.course_hash = member.course_hash
               LEFT JOIN rbms_dan_course dan ON dan.course_hash = member.course_hash
               ORDER BY member.position, member.course_hash"#
        )
        .fetch_all(database)
        .await?;
        let mut courses: HashMap<String, Vec<ListedCourse>> = HashMap::new();
        for member in members {
            courses.entry(member.group_id).or_default().push(ListedCourse {
                course_hash: member.course_hash,
                name: member.name,
                stage_count: member.stage_count,
                active: member.active,
                dan: read_dan(member.system.as_deref(), member.label, member.rank).map(ListedDan::from),
            });
        }
        let groups = groups.into_iter().filter_map(|group| {
            let source = SourceRow {
                source_id: group.source_id,
                kind: group.kind,
                source_name: group.source_name,
                maker: group.maker,
                page_url: group.page_url,
                file_url: group.file_url,
                retrieved_at: group.retrieved_at,
                file_sha256: group.file_sha256,
                detail: group.detail,
            };
            Some(ListedGroup {
                source: source.read()?,
                courses: courses.remove(&group.id).unwrap_or_default(),
                id: group.id,
                name: group.name,
                keys: group.keys,
            })
        });
        Ok(Catalog { groups: groups.collect() })
    }

    /// A course of the catalog. Those that somebody brought along are not in it.
    pub async fn catalog_entry(&self, course_hash: &str) -> Result<Option<CatalogEntry>> {
        let database = &self.services.database;
        let row = sqlx::query!(
            r#"SELECT course.name, member.active AS "active: bool", course_group.id, course_group.name AS group_name, course_group.`keys`,
                      source.id AS source_id, source.kind, source.name AS source_name, source.maker, source.page_url, source.file_url,
                      source.retrieved_at, source.file_sha256, source.detail,
                      dan.`system` AS "system?", dan.label AS "label?", dan.`rank` AS "rank?"
               FROM rbms_course_group_member member JOIN rbms_course course ON course.course_hash = member.course_hash
               JOIN rbms_course_group course_group ON course_group.id = member.group_id
               JOIN rbms_course_source source ON source.id = course_group.source_id
               LEFT JOIN rbms_dan_course dan ON dan.course_hash = member.course_hash
               WHERE member.course_hash = ? ORDER BY course_group.position, course_group.id LIMIT 1"#,
            course_hash
        )
        .fetch_optional(database)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let source = SourceRow {
            source_id: row.source_id,
            kind: row.kind,
            source_name: row.source_name,
            maker: row.maker,
            page_url: row.page_url,
            file_url: row.file_url,
            retrieved_at: row.retrieved_at,
            file_sha256: row.file_sha256,
            detail: row.detail,
        };
        let Some(source) = source.read() else {
            return Ok(None);
        };
        let charts = self.course_charts(course_hash).await?.into_iter().enumerate();
        Ok(Some(CatalogEntry {
            course_hash: course_hash.to_owned(),
            name: row.name,
            active: row.active,
            group: GroupHead {
                id: row.id,
                name: row.group_name,
                keys: row.keys,
            },
            source,
            dan: read_dan(row.system.as_deref(), row.label, row.rank).map(ListedDan::from),
            charts: charts
                .map(|(position, chart)| Stage {
                    position,
                    md5: chart.md5,
                    sha256: chart.sha256,
                    title: chart.title,
                })
                .collect(),
        }))
    }

    /// The charts of a course in their order. Some are only known by one of their hashes.
    pub(super) async fn course_charts(&self, course_hash: &str) -> Result<Vec<CourseChart>> {
        let rows = sqlx::query!(
            r#"SELECT stage.md5, stage.chart_sha256, stage.title, chart.md5 AS "chart_md5?"
               FROM rbms_course_chart stage LEFT JOIN rbms_chart chart ON chart.sha256 = stage.chart_sha256
               WHERE stage.course_hash = ? ORDER BY stage.position"#,
            course_hash
        );
        let rows = rows.fetch_all(&self.services.database).await?.into_iter();
        Ok(rows
            .map(|row| CourseChart {
                md5: if row.md5.is_empty() {
                    row.chart_md5.unwrap_or_default()
                } else {
                    row.md5
                },
                sha256: row.chart_sha256,
                title: row.title,
            })
            .collect())
    }
}

#[derive(FromRow)]
struct StoredCourse {
    course_hash: String,
    name: String,
    lntype: i32,
    constraint: Option<Value>,
    trophy: Option<Value>,
    system: Option<String>,
    label: Option<String>,
    rank: Option<i32>,
}

#[derive(FromRow)]
struct StoredChart {
    course_hash: String,
    chart_sha256: String,
    md5: String,
    title: String,
}

/// Adds a list of values that a column may have. An empty list would be no statement.
pub fn push_list<'a>(query: &mut QueryBuilder<MySql>, values: impl IntoIterator<Item = &'a str>) {
    query.push(" IN (");
    let mut list = query.separated(", ");
    for value in values {
        list.push_bind(value.to_owned());
    }
    query.push(")");
}

/// Writes something like the original has stored it, for comparing it whatever order the names are in.
fn sorted(value: &impl Serialize) -> Result<String> {
    let value = serde_json::to_value(value).map_err(|error| RbmsError::internal(error.to_string()))?;
    Ok(json::to_sorted_string(&value))
}

fn is_same(stored: &StoredCourse, charts: &[&StoredChart], course: &Course) -> Result<bool> {
    let has_same_charts = charts.len() == course.charts.len()
        && charts
            .iter()
            .zip(&course.charts)
            .all(|(stored, chart)| stored.md5 == chart.md5 && stored.chart_sha256 == chart.sha256 && stored.title == chart.title);
    let dan = read_dan(stored.system.as_deref(), stored.label.clone(), stored.rank);
    Ok(stored.name == course.name
        && stored.lntype == course.lntype
        && has_same_charts
        && dan == course.dan
        && sorted(&stored.constraint)? == sorted(&course.constraint)?
        && sorted(&stored.trophy)? == sorted(&course.trophy)?)
}

async fn stored_courses(database: &MySqlPool, group: &CourseGroup) -> Result<(HashMap<String, StoredCourse>, Vec<StoredChart>)> {
    if group.courses.is_empty() {
        return Ok(Default::default());
    }
    let hashes = || group.courses.iter().map(|course| course.course_hash.as_str());
    let mut query = QueryBuilder::new(
        "SELECT course.course_hash, course.name, course.lntype, course.`constraint`, course.trophy, dan.`system`, dan.label, dan.`rank`
         FROM rbms_course course LEFT JOIN rbms_dan_course dan ON dan.course_hash = course.course_hash WHERE course.course_hash",
    );
    push_list(&mut query, hashes());
    let courses: Vec<StoredCourse> = query.build_query_as().fetch_all(database).await?;
    let mut query = QueryBuilder::new("SELECT course_hash, chart_sha256, md5, title FROM rbms_course_chart WHERE course_hash");
    push_list(&mut query, hashes());
    let charts = query.push(" ORDER BY position").build_query_as().fetch_all(database).await?;
    Ok((
        courses.into_iter().map(|course| (course.course_hash.clone(), course)).collect(),
        charts,
    ))
}

/// Finds out what storing a group would change, and which courses are no longer in it.
async fn plan_group(database: &MySqlPool, group: &CourseGroup) -> Result<(GroupPlan, Vec<String>)> {
    let members = sqlx::query!(
        r#"SELECT course_hash, position, active AS "active: bool" FROM rbms_course_group_member WHERE group_id = ?"#,
        group.id
    );
    let members = members.fetch_all(database).await?;
    let (stored, charts) = stored_courses(database, group).await?;
    let mut plan = GroupPlan {
        id: group.id.clone(),
        inserted: 0,
        changed: 0,
        unchanged: 0,
        deactivated: 0,
        dan_courses: 0,
        new_dan_hashes: Vec::new(),
    };
    for (course, position) in group.courses.iter().zip(0..) {
        let hash = &course.course_hash;
        let existing = stored.get(hash);
        if course.dan.is_some() {
            plan.dan_courses += 1;
            if existing.is_none_or(|existing| read_dan(existing.system.as_deref(), existing.label.clone(), existing.rank).is_none()) {
                plan.new_dan_hashes.push(hash.clone());
            }
        }
        let Some(existing) = existing else {
            plan.inserted += 1;
            continue;
        };
        let is_in_place = members
            .iter()
            .any(|member| member.course_hash == *hash && member.position == position && member.active);
        let charts: Vec<_> = charts.iter().filter(|chart| chart.course_hash == *hash).collect();
        if is_in_place && is_same(existing, &charts, course)? {
            plan.unchanged += 1;
        } else {
            plan.changed += 1;
        }
    }
    let listed: HashSet<_> = group.courses.iter().map(|course| course.course_hash.as_str()).collect();
    let missing = members
        .into_iter()
        .filter(|member| member.active && !listed.contains(member.course_hash.as_str()));
    let missing: Vec<_> = missing.map(|member| member.course_hash).collect();
    plan.deactivated = missing.len();
    Ok((plan, missing))
}

/// Tells what [`store`] would change, without changing anything.
pub async fn plan(database: &MySqlPool, definition: &CourseDefinition) -> Result<Vec<GroupPlan>> {
    let mut plans = Vec::new();
    for group in &definition.groups {
        plans.push(plan_group(database, group).await?.0);
    }
    Ok(plans)
}

/// Stores the courses of a source, each group at once. Courses that the source no longer lists stay, but are no longer active, and keep
/// their dan. Tells what has changed.
pub async fn store(database: &MySqlPool, definition: &CourseDefinition) -> Result<Vec<GroupPlan>> {
    let mut plans = Vec::new();
    for group in &definition.groups {
        let (plan, missing) = plan_group(database, group).await?;
        retry_locked(|| store_group(database, &definition.source, group, &missing)).await?;
        plans.push(plan);
    }
    Ok(plans)
}

async fn store_group(database: &MySqlPool, source: &CourseSource, group: &CourseGroup, missing: &[String]) -> sqlx::Result<()> {
    let mut transaction = database.begin().await?;
    sqlx::query!(
        "INSERT INTO rbms_course_source (id, kind, name, maker, page_url, file_url, retrieved_at, file_sha256, detail, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) AS new
         ON DUPLICATE KEY UPDATE kind = new.kind, name = new.name, maker = new.maker, page_url = new.page_url, file_url = new.file_url,
             retrieved_at = new.retrieved_at, file_sha256 = new.file_sha256, detail = new.detail, updated_at = new.updated_at",
        source.id,
        <&str>::from(source.kind),
        source.name,
        source.maker,
        source.page_url,
        source.file_url,
        source.retrieved_at,
        source.file_sha256,
        Json(&source.detail),
        Timestamp::now()
    )
    .execute(&mut *transaction)
    .await?;
    sqlx::query!(
        "INSERT INTO rbms_course_group (id, source_id, name, `keys`, position) VALUES (?, ?, ?, ?, ?) AS new
         ON DUPLICATE KEY UPDATE source_id = new.source_id, name = new.name, `keys` = new.`keys`, position = new.position",
        group.id,
        source.id,
        group.name,
        group.keys,
        group.position
    )
    .execute(&mut *transaction)
    .await?;
    for (course, position) in group.courses.iter().zip(0_i32..) {
        store_course(&mut transaction, &source.id, course).await?;
        sqlx::query!(
            "INSERT INTO rbms_course_group_member (group_id, course_hash, position, active) VALUES (?, ?, ?, TRUE) AS new
             ON DUPLICATE KEY UPDATE position = new.position, active = TRUE",
            group.id,
            course.course_hash,
            position
        )
        .execute(&mut *transaction)
        .await?;
    }
    for hash in missing {
        sqlx::query!(
            "UPDATE rbms_course_group_member SET active = FALSE WHERE group_id = ? AND course_hash = ?",
            group.id,
            hash
        )
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await
}

async fn store_course(connection: &mut sqlx::MySqlConnection, source_id: &str, course: &Course) -> sqlx::Result<()> {
    let hash = &course.course_hash;
    sqlx::query!(
        "INSERT INTO rbms_course (course_hash, name, lntype, `constraint`, trophy, extra) VALUES (?, ?, ?, ?, ?, ?) AS new
         ON DUPLICATE KEY UPDATE name = new.name, lntype = new.lntype, `constraint` = new.`constraint`, trophy = new.trophy, extra = new.extra",
        hash,
        course.name,
        course.lntype,
        Json(&course.constraint),
        Json(&course.trophy),
        Json(HashMap::from([("source_id", source_id)]))
    )
    .execute(&mut *connection)
    .await?;
    sqlx::query!("DELETE FROM rbms_course_chart WHERE course_hash = ?", hash)
        .execute(&mut *connection)
        .await?;
    if !course.charts.is_empty() {
        let mut query = QueryBuilder::new("INSERT INTO rbms_course_chart (course_hash, position, chart_sha256, md5, title) ");
        query.push_values(course.charts.iter().zip(0_i32..), |mut row, (chart, position)| {
            row.push_bind(hash)
                .push_bind(position)
                .push_bind(&chart.sha256)
                .push_bind(&chart.md5)
                .push_bind(&chart.title);
        });
        query.build().execute(&mut *connection).await?;
    }
    let Some(dan) = &course.dan else {
        sqlx::query!("DELETE FROM rbms_dan_course WHERE course_hash = ?", hash)
            .execute(connection)
            .await?;
        return Ok(());
    };
    sqlx::query!(
        "INSERT INTO rbms_dan_course (course_hash, `system`, label, `rank`) VALUES (?, ?, ?, ?) AS new
         ON DUPLICATE KEY UPDATE `system` = new.`system`, label = new.label, `rank` = new.`rank`",
        hash,
        <&str>::from(dan.system),
        dan.label,
        dan.rank
    )
    .execute(connection)
    .await?;
    Ok(())
}
