//! Tables that an administrator stores. They are apart from those that the pages show.

use std::collections::HashSet;

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::{MySqlPool, QueryBuilder, query, query_as, types::Json};

use crate::{
    error::retry_locked,
    extract::Reason,
    javascript::{json, number::deserialize_integer},
    rbms::{Rbms, error::Result},
};

const MAX_ID_LENGTH: usize = 64;
const MAX_NAME_LENGTH: usize = 255;
const MAX_URL_LENGTH: usize = 512;
const MAX_FOLDER_ID_LENGTH: usize = 64;
const MAX_COURSE_HASH_LENGTH: usize = 128;
const MD5_LENGTH: usize = 32;
const SHA256_LENGTH: usize = 64;
/// What the database takes for JSON: how deep it may be, and how long a name in it.
const MAX_JSON_DEPTH: usize = 100;
const MAX_JSON_NAME_BYTES: usize = 65_535;
/// A statement can only have so many values.
const ROWS_IN_STATEMENT: usize = 1000;

/// A table as an administrator sends it.
#[derive(Deserialize, Validate)]
pub struct TableInput {
    #[serde(default = "first_version", deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1))]
    #[allow(dead_code, reason = "only its form is checked")]
    api_version: i64,
    #[garde(custom(length(1, MAX_ID_LENGTH)))]
    id: String,
    #[serde(default)]
    #[garde(custom(length(0, MAX_NAME_LENGTH)))]
    name: String,
    #[garde(inner(custom(length(0, MAX_URL_LENGTH))))]
    url: Option<String>,
    #[serde(default)]
    #[garde(custom(can_be_named(&self.id)), dive)]
    folders: Vec<FolderInput>,
    #[serde(default)]
    #[garde(dive)]
    courses: Vec<CourseInput>,
    #[serde(default)]
    #[garde(custom(can_be_stored))]
    extra: Map<String, Value>,
}

#[derive(Deserialize, Validate)]
struct FolderInput {
    #[serde(default)]
    #[garde(custom(length(0, MAX_NAME_LENGTH)))]
    name: String,
    #[serde(default)]
    #[garde(dive)]
    charts: Vec<ChartInput>,
}

#[derive(Deserialize, Validate)]
struct ChartInput {
    #[serde(default)]
    #[garde(custom(hash(MD5_LENGTH)))]
    #[allow(dead_code, reason = "only its form is checked")]
    md5: String,
    #[serde(default)]
    #[garde(custom(hash(SHA256_LENGTH)))]
    sha256: String,
}

/// A course that belongs to a table. Only its hash is stored, everything else is known from the course itself.
#[derive(Deserialize, Validate)]
#[allow(dead_code, reason = "only the form of most fields is checked")]
struct CourseInput {
    #[garde(custom(length(1, MAX_COURSE_HASH_LENGTH)))]
    course_hash: String,
    #[serde(default)]
    #[garde(custom(length(0, MAX_NAME_LENGTH)))]
    name: String,
    #[serde(default, deserialize_with = "deserialize_integer")]
    #[garde(skip)]
    lntype: i32,
    #[serde(default)]
    #[garde(dive)]
    charts: Vec<ChartInput>,
    #[serde(default)]
    #[garde(skip)]
    constraint: Vec<String>,
    #[serde(default)]
    #[garde(skip)]
    trophy: Vec<TrophyInput>,
    #[serde(default)]
    #[garde(custom(can_be_stored))]
    extra: Map<String, Value>,
}

#[derive(Deserialize)]
#[allow(dead_code, reason = "only its form is checked")]
struct TrophyInput {
    name: String,
    #[serde(default)]
    scorerate: f64,
    #[serde(default)]
    smissrate: f64,
}

#[derive(Debug, Serialize)]
pub struct RegisteredTable {
    id: String,
    name: String,
    url: Option<String>,
    folders: Vec<Folder>,
    courses: Vec<Course>,
    extra: Value,
}

#[derive(Debug, Serialize)]
struct Folder {
    name: String,
    charts: Vec<FolderChart>,
}

#[derive(Clone, Debug, Serialize)]
struct FolderChart {
    md5: String,
    sha256: String,
}

#[derive(Clone, Debug, Serialize)]
struct Course {
    course_hash: String,
    name: String,
    lntype: i32,
    charts: Vec<FolderChart>,
    constraint: Value,
    trophy: Value,
    extra: Value,
}

struct TableRow {
    id: String,
    name: String,
    url: Option<String>,
    extra: Option<Json<Value>>,
}

struct FolderRow {
    id: String,
    table_id: String,
    name: String,
}

struct ChartRow {
    /// The folder or the course that has the chart.
    owner: String,
    md5: String,
    sha256: String,
}

struct CourseRow {
    table_id: String,
    linked_hash: String,
    course_hash: String,
    name: String,
    lntype: i32,
    constraint: Option<Json<Value>>,
    trophy: Option<Json<Value>>,
    extra: Option<Json<Value>>,
}

const fn first_version() -> i64 {
    1
}

fn length(min: usize, max: usize) -> impl FnOnce(&str, &()) -> garde::Result {
    move |text, ()| {
        let length = text.chars().count();
        if length < min {
            Err(Reason::TooShort.with_limit(min))
        } else if length > max {
            Err(Reason::TooLong.with_limit(max))
        } else {
            Ok(())
        }
    }
}

/// Accepts a hash and the beginning of one, as the game leaves out what it does not know.
fn hash(max: usize) -> impl FnOnce(&str, &()) -> garde::Result {
    move |hash, ()| {
        length(0, max)(hash, &())?;
        if hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
            Ok(())
        } else {
            Err(Reason::InvalidFormat.into())
        }
    }
}

/// Folders are stored under the id of the table with their position behind it, which has to fit as well.
fn can_be_named(table_id: &str) -> impl FnOnce(&Vec<FolderInput>, &()) -> garde::Result {
    move |folders, ()| {
        let longest = folders.len().checked_sub(1).map(|last| folder_id(table_id, last));
        if longest.is_some_and(|id| id.encode_utf16().count() > MAX_FOLDER_ID_LENGTH) {
            Err(Reason::TooLong.with_limit(MAX_FOLDER_ID_LENGTH))
        } else {
            Ok(())
        }
    }
}

fn can_be_stored(fields: &Map<String, Value>, (): &()) -> garde::Result {
    if fits(fields, MAX_JSON_DEPTH - 1) {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

/// Looks no deeper than the database would.
fn fits(fields: &Map<String, Value>, depth: usize) -> bool {
    fields
        .iter()
        .all(|(name, value)| name.len() <= MAX_JSON_NAME_BYTES && value_fits(value, depth))
}

fn value_fits(value: &Value, depth: usize) -> bool {
    let Some(below) = depth.checked_sub(1) else {
        return false;
    };
    match value {
        Value::Array(items) => items.iter().all(|item| value_fits(item, below)),
        Value::Object(fields) => fits(fields, below),
        _ => true,
    }
}

fn folder_id(table_id: &str, position: usize) -> String {
    format!("{table_id}#{position}")
}

impl Rbms {
    pub async fn registered_tables(&self) -> Result<Vec<RegisteredTable>> {
        Ok(read(&self.services.database, None).await?)
    }

    pub async fn registered_table(&self, id: &str) -> Result<Option<RegisteredTable>> {
        Ok(read(&self.services.database, Some(id)).await?.into_iter().next())
    }

    /// Stores a table and replaces all of its folders and courses. Each of the three steps stands for itself, as in the original: when
    /// one fails because of a chart that is in a folder twice, for example, those before it stay.
    pub async fn register_table(&self, table: &TableInput) -> Result<Option<RegisteredTable>> {
        let database = &self.services.database;
        let extra = json::to_string(&Value::Object(table.extra.clone()));
        query!(
            "INSERT INTO rbms_difficulty_table (id, name, url, extra) VALUES (?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE name = new.name, url = new.url, extra = new.extra",
            table.id,
            table.name,
            table.url,
            extra
        )
        .execute(database)
        .await?;
        retry_locked(|| replace_folders(database, table)).await?;
        retry_locked(|| replace_courses(database, table)).await?;
        self.registered_table(&table.id).await
    }
}

async fn replace_folders(database: &MySqlPool, table: &TableInput) -> sqlx::Result<()> {
    let mut transaction = database.begin().await?;
    query!(
        "DELETE rbms_table_chart FROM rbms_table_chart
         JOIN rbms_table_folder ON rbms_table_folder.id = rbms_table_chart.folder_id
         WHERE rbms_table_folder.table_id = ?",
        table.id
    )
    .execute(&mut *transaction)
    .await?;
    query!("DELETE FROM rbms_table_folder WHERE table_id = ?", table.id)
        .execute(&mut *transaction)
        .await?;
    let folders = table.folders.iter().enumerate();
    let folders: Vec<_> = folders
        .map(|(position, folder)| (folder_id(&table.id, position), position, folder))
        .collect();
    for folders in folders.chunks(ROWS_IN_STATEMENT) {
        let mut insert = QueryBuilder::new("INSERT INTO rbms_table_folder (id, table_id, name, position) ");
        insert.push_values(folders, |mut row, (id, position, folder)| {
            row.push_bind(id)
                .push_bind(&table.id)
                .push_bind(&folder.name)
                .push_bind(i32::try_from(*position).unwrap_or(i32::MAX));
        });
        insert.build().execute(&mut *transaction).await?;
    }
    let charts = folders
        .iter()
        .flat_map(|(id, _, folder)| folder.charts.iter().map(move |chart| (id, &chart.sha256)));
    let charts: Vec<_> = charts.filter(|(_, sha256)| !sha256.is_empty()).collect();
    for charts in charts.chunks(ROWS_IN_STATEMENT) {
        let mut insert = QueryBuilder::new("INSERT INTO rbms_table_chart (folder_id, chart_sha256) ");
        insert.push_values(charts, |mut row, (folder_id, sha256)| {
            row.push_bind(*folder_id).push_bind(*sha256);
        });
        insert.build().execute(&mut *transaction).await?;
    }
    transaction.commit().await
}

async fn replace_courses(database: &MySqlPool, table: &TableInput) -> sqlx::Result<()> {
    let mut transaction = database.begin().await?;
    query!("DELETE FROM rbms_table_course WHERE table_id = ?", table.id)
        .execute(&mut *transaction)
        .await?;
    for courses in table.courses.chunks(ROWS_IN_STATEMENT) {
        let mut insert = QueryBuilder::new("INSERT INTO rbms_table_course (table_id, course_hash) ");
        insert.push_values(courses, |mut row, course| {
            row.push_bind(&table.id).push_bind(&course.course_hash);
        });
        insert.build().execute(&mut *transaction).await?;
    }
    transaction.commit().await
}

/// Reads one table or all of them. A course that several tables have is listed as often in each of them, as in the original.
async fn read(database: &MySqlPool, id: Option<&str>) -> sqlx::Result<Vec<RegisteredTable>> {
    let tables = query_as!(
        TableRow,
        r#"SELECT id, name, url, extra AS "extra: Json<Value>" FROM rbms_difficulty_table WHERE ? IS NULL OR id = ? ORDER BY id"#,
        id,
        id
    );
    let tables = tables.fetch_all(database).await?;
    if tables.is_empty() {
        return Ok(Vec::new());
    }
    let folders = query_as!(
        FolderRow,
        "SELECT id, table_id, name FROM rbms_table_folder WHERE ? IS NULL OR table_id = ? ORDER BY position, id",
        id,
        id
    );
    let folders = folders.fetch_all(database).await?;
    let charts = query_as!(
        ChartRow,
        r#"SELECT content.folder_id AS owner, COALESCE(chart.md5, '') AS "md5!: String", content.chart_sha256 AS sha256
           FROM rbms_table_chart content
           JOIN rbms_table_folder folder ON folder.id = content.folder_id
           LEFT JOIN rbms_chart chart ON chart.sha256 = content.chart_sha256
           WHERE ? IS NULL OR folder.table_id = ?
           ORDER BY content.folder_id, content.chart_sha256"#,
        id,
        id
    );
    let charts = if folders.is_empty() {
        Vec::new()
    } else {
        charts.fetch_all(database).await?
    };
    let courses = read_courses(database, id).await?;

    let table = |table: TableRow| {
        let folders = folders.iter().filter(|folder| folder.table_id == table.id);
        let folders = folders.map(|folder| Folder {
            name: folder.name.clone(),
            charts: charts_of(&charts, &folder.id),
        });
        let hashes = courses.iter().filter(|(link, _)| link.table_id == table.id);
        let hashes: HashSet<&str> = hashes.map(|(link, _)| link.linked_hash.as_str()).collect();
        let courses = courses.iter().filter(|(_, course)| hashes.contains(course.course_hash.as_str()));
        RegisteredTable {
            folders: folders.collect(),
            courses: courses.map(|(_, course)| course.clone()).collect(),
            id: table.id,
            name: table.name,
            url: table.url,
            extra: or_empty(table.extra, Value::Object(Map::new())),
        }
    };
    Ok(tables.into_iter().map(table).collect())
}

async fn read_courses(database: &MySqlPool, table_id: Option<&str>) -> sqlx::Result<Vec<(CourseRow, Course)>> {
    let courses = query_as!(
        CourseRow,
        r#"SELECT link.table_id, link.course_hash AS linked_hash, course.course_hash, course.name, course.lntype,
                  course.`constraint` AS "constraint: Json<Value>", course.trophy AS "trophy: Json<Value>",
                  course.extra AS "extra: Json<Value>"
           FROM rbms_table_course link
           JOIN rbms_course course ON course.course_hash = link.course_hash
           WHERE ? IS NULL OR link.table_id = ?
           ORDER BY link.table_id, link.course_hash"#,
        table_id,
        table_id
    );
    let courses = courses.fetch_all(database).await?;
    if courses.is_empty() {
        return Ok(Vec::new());
    }
    let charts = query_as!(
        ChartRow,
        r#"SELECT stage.course_hash AS owner, stage.chart_sha256 AS sha256,
                  COALESCE(NULLIF(stage.md5, ''), chart.md5, '') AS "md5!: String"
           FROM (SELECT DISTINCT course_hash FROM rbms_table_course WHERE ? IS NULL OR table_id = ?) link
           JOIN rbms_course_chart stage ON stage.course_hash = link.course_hash
           LEFT JOIN rbms_chart chart ON chart.sha256 = stage.chart_sha256
           ORDER BY stage.course_hash, stage.position"#,
        table_id,
        table_id
    );
    let charts = charts.fetch_all(database).await?;
    let courses = courses.into_iter().map(|mut row| {
        let course = Course {
            course_hash: row.course_hash.clone(),
            name: row.name.clone(),
            lntype: row.lntype,
            charts: charts_of(&charts, &row.course_hash),
            constraint: or_empty(row.constraint.take(), Value::Array(Vec::new())),
            trophy: or_empty(row.trophy.take(), Value::Array(Vec::new())),
            extra: or_empty(row.extra.take(), Value::Object(Map::new())),
        };
        (row, course)
    });
    Ok(courses.collect())
}

fn charts_of(charts: &[ChartRow], owner: &str) -> Vec<FolderChart> {
    let charts = charts.iter().filter(|chart| chart.owner == owner);
    let charts = charts.map(|chart| FolderChart {
        md5: chart.md5.clone(),
        sha256: chart.sha256.clone(),
    });
    charts.collect()
}

fn or_empty(value: Option<Json<Value>>, empty: Value) -> Value {
    value.map(|Json(value)| value).filter(|value| !value.is_null()).unwrap_or(empty)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use sqlx::mysql::MySqlPoolOptions;

    use super::*;
    use crate::{
        golden,
        rbms::{extract::parse, testing::GameServer},
    };

    #[tokio::test]
    async fn stores_tables_in_few_statements() {
        let server = GameServer::start("rbms_registered_statements").await;
        let options = server.database().connect_options().as_ref().clone();
        let database = MySqlPoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
        let inserts = async || {
            let count = sqlx::query_as("SHOW SESSION STATUS LIKE 'Com_insert'").fetch_one(&database);
            let (_, count): (String, String) = count.await.unwrap();
            count.parse::<usize>().unwrap()
        };
        query!("INSERT INTO rbms_difficulty_table (id, name) VALUES ('many', '')")
            .execute(&database)
            .await
            .unwrap();
        // Half of the folders have two charts.
        let folder = |number: usize| {
            let charts: Vec<Value> = (0..number % 2 * 2)
                .map(|chart| json!({ "sha256": format!("{chart:064x}") }))
                .collect();
            json!({ "name": number.to_string(), "charts": charts })
        };
        for (count, statements) in [(12, 3), (1001, 5), (0, 0)] {
            let folders: Vec<Value> = (0..count).map(folder).collect();
            let courses: Vec<Value> = (0..count).map(|number| json!({ "course_hash": format!("{number:04}") })).collect();
            let input = json!({ "id": "many", "folders": folders, "courses": courses });
            let input = parse::<TableInput>(input.to_string().as_bytes()).unwrap();
            let before = inserts().await;
            replace_folders(&database, &input).await.unwrap();
            replace_courses(&database, &input).await.unwrap();
            assert_eq!(inserts().await - before, statements, "{count}");
            let stored = read(&database, Some("many")).await.unwrap().remove(0);
            let names: Vec<_> = stored.folders.iter().map(|folder| folder.name.clone()).collect();
            assert_eq!(names, (0..count).map(|number| number.to_string()).collect::<Vec<_>>());
            let is_whole = |(number, folder): (usize, &Folder)| folder.charts.len() == number % 2 * 2;
            assert!(stored.folders.iter().enumerate().all(is_whole));
            let links = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM rbms_table_course WHERE table_id = 'many'");
            assert_eq!(links.fetch_one(&database).await.unwrap(), i64::try_from(count).unwrap());
        }
        database.close().await;
        server.stop().await;
    }

    #[test]
    fn accepts_the_same_tables_as_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/table-input.json")) {
            let refused = parse::<TableInput>(input.to_string().as_bytes()).err();
            let field = refused.as_ref().and_then(|error| error.field());
            assert_eq!(field, output.as_str(), "{input}");
        }
    }

    #[test]
    fn stores_no_json_that_the_database_refuses() {
        let accepts = |extra: Value| parse::<TableInput>(json!({ "id": "a", "extra": extra }).to_string().as_bytes()).is_ok();
        let nested = |depth: usize| (1..depth).fold(json!(1), |value, _| json!({ "a": [value] }));
        for (extra, expected) in [
            (nested(50), true),
            (nested(51), false),
            (json!({ "k".repeat(65_535): 1 }), true),
            (json!({ "k".repeat(65_536): 1 }), false),
            (json!({ "가".repeat(21_845): 1 }), true),
            (json!({ "가".repeat(21_846): 1 }), false),
        ] {
            assert_eq!(accepts(extra), expected);
        }
    }
}
