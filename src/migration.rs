use std::{
    collections::BTreeSet,
    io::{self, Write},
};

use include_dir::{Dir, include_dir};
use sqlx::{
    Connection, Executor, MySqlConnection, MySqlExecutor, MySqlPool,
    migrate::{MigrateError, Migration, Migrator},
    query_as, query_scalar,
};

use crate::database::error_number;

/// Every change to the structure of the database, in the order in which they are applied.
static MIGRATIONS: Migrator = sqlx::migrate!();
/// Queries that find what keeps the migration of the same name from being applied. Each row they return describes one problem.
static CHECKS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/database/checks");

/// Changing a table waits for the requests that use it, and all later ones wait for the change.
const WAIT_FOR_TABLE: &str = "SET SESSION lock_wait_timeout = 30";
const UNKNOWN_TABLE: u16 = 1146;

/// What `/hub migrate` is asked to do.
#[derive(Clone, Copy, Debug)]
pub enum MigrationCommand {
    /// Applies what is missing.
    Apply,
    /// Shows what is missing and what keeps it from being applied.
    Check,
    /// Records the migrations up to this version as applied, for a database whose tables were made without them.
    Baseline(i64),
}

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error("DB 요청이 실패했습니다: {0}")]
    Database(#[from] sqlx::Error),
    #[error("마이그레이션이 실패했습니다: {0}")]
    Migration(#[from] MigrateError),
    #[error("결과를 출력하지 못했습니다: {0}")]
    Output(#[from] io::Error),
    #[error("표가 이미 있는데 적용한 기록이 없습니다. migrate --baseline <번호> 로 지금의 구조가 어느 번호까지인지 먼저 적으세요")]
    NotRecorded,
    #[error("적용한 기록이 이미 있어 기준을 적을 수 없습니다")]
    AlreadyRecorded,
    #[error("{0} 번 마이그레이션이 없습니다")]
    UnknownVersion(i64),
    #[error("그 번호까지 적용했다면 있어야 할 표가 없습니다: {0}")]
    MissingTables(String),
    #[error("{0} 번이 중간에 실패했습니다. 어디까지 바뀌었는지 확인해 되돌리고 hub_migration 에서 이 행을 지운 뒤 다시 실행하세요")]
    Unfinished(i64),
    #[error("먼저 정리할 것이 {0}건 있어 아무것도 바꾸지 않았습니다")]
    Blocked(usize),
}

type Result<T, E = MigrationError> = std::result::Result<T, E>;

/// Brings the structure of a database up to date, or shows what that would take.
pub async fn migrate(database_url: &str, command: MigrationCommand, output: impl Write) -> Result<()> {
    let mut connection = MySqlConnection::connect(database_url).await?;
    connection.execute(WAIT_FOR_TABLE).await?;
    match command {
        MigrationCommand::Apply => apply(&mut connection, output).await?,
        MigrationCommand::Check => check(&mut connection, output).await?,
        MigrationCommand::Baseline(version) => baseline(&mut connection, version, output).await?,
    }
    Ok(connection.close().await?)
}

/// The names of the migrations that a database still needs before this server can use it. Newer ones that this server does not know
/// are fine, because an earlier version of the server has to keep working after a later one was started.
pub async fn unapplied_migrations(database: &MySqlPool) -> sqlx::Result<Vec<String>> {
    let recorded = recorded(database).await?;
    Ok(MIGRATIONS
        .iter()
        .filter(|migration| !recorded.contains(&(migration.version, true)))
        .map(name)
        .collect())
}

async fn apply(connection: &mut MySqlConnection, mut output: impl Write) -> Result<()> {
    let missing = missing(connection).await?;
    let problems = problems(connection, &missing).await?;
    if !problems.is_empty() {
        return report(&problems, output);
    }
    for migration in &missing {
        writeln!(output, "적용: {}", name(migration))?;
        MIGRATIONS.run_to(migration.version, &mut *connection).await?;
    }
    // Also notices files that were changed after they had been applied.
    MIGRATIONS.run(&mut *connection).await?;
    writeln!(output, "DB 의 구조가 최신입니다.")?;
    Ok(())
}

async fn check(connection: &mut MySqlConnection, mut output: impl Write) -> Result<()> {
    let missing = missing(connection).await?;
    for migration in &missing {
        writeln!(output, "적용할 것: {}", name(migration))?;
    }
    let problems = problems(connection, &missing).await?;
    if !problems.is_empty() {
        return report(&problems, output);
    }
    writeln!(output, "먼저 정리할 것이 없습니다.")?;
    Ok(())
}

async fn baseline(connection: &mut MySqlConnection, version: i64, mut output: impl Write) -> Result<()> {
    if !MIGRATIONS.version_exists(version) {
        return Err(MigrationError::UnknownVersion(version));
    }
    if !recorded(&mut *connection).await?.is_empty() {
        return Err(MigrationError::AlreadyRecorded);
    }
    let existing = tables(connection).await?;
    let expected = MIGRATIONS.iter().filter(|migration| migration.version <= version);
    let absent: Vec<_> = expected
        .flat_map(created_tables)
        .filter(|table| !existing.contains(*table))
        .collect();
    if !absent.is_empty() {
        return Err(MigrationError::MissingTables(absent.join(", ")));
    }
    MIGRATIONS.skip(&mut *connection, Some(version)).await?;
    writeln!(output, "{version} 번까지 적용한 것으로 적었습니다.")?;
    Ok(())
}

fn report(problems: &[String], mut output: impl Write) -> Result<()> {
    for problem in problems {
        writeln!(output, "{problem}")?;
    }
    Err(MigrationError::Blocked(problems.len()))
}

/// The migrations that were not applied yet.
async fn missing(connection: &mut MySqlConnection) -> Result<Vec<&'static Migration>> {
    let recorded = recorded(&mut *connection).await?;
    if let Some((version, _)) = recorded.iter().find(|(_, is_finished)| !is_finished) {
        return Err(MigrationError::Unfinished(*version));
    }
    if recorded.is_empty() {
        let existing = tables(connection).await?;
        let first = MIGRATIONS.iter().next().into_iter();
        if first.flat_map(created_tables).any(|table| existing.contains(table)) {
            return Err(MigrationError::NotRecorded);
        }
    }
    Ok(MIGRATIONS
        .iter()
        .filter(|migration| !recorded.contains(&(migration.version, true)))
        .collect())
}

/// Describes what has to be cleaned up before the migrations can be applied.
async fn problems(connection: &mut MySqlConnection, missing: &[&Migration]) -> Result<Vec<String>> {
    let existing = tables(connection).await?;
    let mut problems = Vec::new();
    for migration in missing {
        let name = name(migration);
        let made_before = created_tables(migration).filter(|table| existing.contains(*table));
        problems.extend(made_before.map(|table| format!("{name}: {table} 표가 이미 있습니다")));

        let check = CHECKS.get_file(format!("{name}.sql")).and_then(include_dir::File::contents_utf8);
        let Some(check) = check else { continue };
        match query_scalar::<_, String>(check).fetch_all(&mut *connection).await {
            Ok(found) => problems.extend(found.iter().map(|problem| format!("{name}: {problem}"))),
            // An earlier migration creates the table, so there is nothing in it yet.
            Err(error) if error_number(&error) == Some(UNKNOWN_TABLE) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(problems)
}

/// The versions in the history and whether each was applied to its end.
async fn recorded(database: impl MySqlExecutor<'_>) -> sqlx::Result<BTreeSet<(i64, bool)>> {
    let rows = query_as("SELECT version, success FROM hub_migration").fetch_all(database).await;
    match rows {
        Ok(rows) => Ok(rows.into_iter().collect()),
        Err(error) if error_number(&error) == Some(UNKNOWN_TABLE) => Ok(BTreeSet::new()),
        Err(error) => Err(error),
    }
}

async fn tables(connection: &mut MySqlConnection) -> sqlx::Result<BTreeSet<String>> {
    let names = query_scalar("SELECT TABLE_NAME FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE()");
    Ok(names.fetch_all(connection).await?.into_iter().collect())
}

/// The tables that a migration creates.
fn created_tables(migration: &Migration) -> impl Iterator<Item = &str> {
    let statements = migration.sql.as_str().split("CREATE TABLE `").skip(1);
    statements.filter_map(|statement| Some(statement.split_once('`')?.0))
}

/// The name of the file without its extension.
fn name(migration: &Migration) -> String {
    format!("{}_{}", migration.version, migration.description.replace(' ', "_"))
}

#[cfg(test)]
mod tests {
    use sqlx::{AssertSqlSafe, raw_sql};
    use url::Url;

    use super::*;
    use crate::testing::{create_empty_database, drop_database};

    /// What the names of the files and of the tables that they create start with.
    const APPS: [&str; 7] = ["hub", "trender", "luck", "lazy", "iidx", "trip", "rbms"];
    const BASELINE: i64 = 20_261_226_000_000;
    const STRUCTURE: &str = include_str!("../database/structure.sql");

    async fn run(url: &Url, command: MigrationCommand) -> (Result<()>, String) {
        let mut output = Vec::new();
        let result = migrate(url.as_str(), command, &mut output).await;
        (result, String::from_utf8(output).unwrap())
    }

    /// A database whose tables were made before there were migrations.
    async fn create_previous_database(name: &str) -> (Url, MySqlConnection) {
        let url = create_empty_database(name).await;
        let mut connection = MySqlConnection::connect(url.as_str()).await.unwrap();
        let tables = MIGRATIONS.iter().next().unwrap().sql.clone();
        raw_sql(tables).execute(&mut connection).await.unwrap();
        (url, connection)
    }

    async fn structure(url: &Url) -> Vec<String> {
        let mut connection = MySqlConnection::connect(url.as_str()).await.unwrap();
        query_scalar(STRUCTURE).fetch_all(&mut connection).await.unwrap()
    }

    #[tokio::test]
    async fn an_empty_and_a_previous_database_end_up_the_same() {
        let empty = create_empty_database("migration_empty").await;
        run(&empty, MigrationCommand::Apply).await.0.unwrap();

        let (previous, mut connection) = create_previous_database("migration_previous").await;
        let names = "INSERT INTO tags (tag) VALUES ('バス'), ('パス'), ('cafe'), ('café')";
        raw_sql(names).execute(&mut connection).await.unwrap();
        assert!(matches!(
            run(&previous, MigrationCommand::Apply).await.0,
            Err(MigrationError::NotRecorded)
        ));
        run(&previous, MigrationCommand::Baseline(BASELINE)).await.0.unwrap();
        assert_eq!(recorded(&mut connection).await.unwrap(), BTreeSet::from([(BASELINE, true)]));
        run(&previous, MigrationCommand::Apply).await.0.unwrap();

        let expected = structure(&empty).await;
        assert!(expected.len() > 800, "the structure is empty");
        assert_eq!(structure(&previous).await, expected);
        let tags: i64 = query_scalar("SELECT COUNT(*) FROM tags").fetch_one(&mut connection).await.unwrap();
        assert_eq!(tags, 4);

        let (result, output) = run(&previous, MigrationCommand::Apply).await;
        result.unwrap();
        assert!(!output.contains("적용:"));
        assert!(matches!(
            run(&previous, MigrationCommand::Baseline(BASELINE)).await.0,
            Err(MigrationError::AlreadyRecorded)
        ));
        drop_database(&empty).await;
        drop_database(&previous).await;
    }

    #[tokio::test]
    async fn changes_nothing_while_something_is_in_the_way() {
        let (url, mut connection) = create_previous_database("migration_blocked").await;
        let obstacles = "
            INSERT INTO tags (tagId, tag) VALUES (1, 'Rust'), (2, 'rust');
            INSERT INTO categories (categoryId, category) VALUES (1, 'A'), (2, 'a');
            INSERT INTO verification (id, identifier, value, expires_at) VALUES ('long', REPEAT('a', 256), '', NOW());
            CREATE TABLE trender_sources (id int);
        ";
        raw_sql(obstacles).execute(&mut connection).await.unwrap();
        run(&url, MigrationCommand::Baseline(BASELINE)).await.0.unwrap();
        for command in [MigrationCommand::Check, MigrationCommand::Apply] {
            let (result, output) = run(&url, command).await;
            assert!(matches!(result, Err(MigrationError::Blocked(4))), "{output}");
            for problem in ["1 Rust, 2 rust", "1 A, 2 a", "행: long", "trender_sources 표가"] {
                assert!(output.contains(problem), "{output}");
            }
            assert_eq!(recorded(&mut connection).await.unwrap().len(), 1);
        }

        let removal = "
            DELETE FROM tags WHERE tagId = 2;
            DELETE FROM categories WHERE categoryId = 2;
            DELETE FROM verification;
            DROP TABLE trender_sources;
        ";
        raw_sql(removal).execute(&mut connection).await.unwrap();
        run(&url, MigrationCommand::Check).await.0.unwrap();
        run(&url, MigrationCommand::Apply).await.0.unwrap();
        drop_database(&url).await;
    }

    #[tokio::test]
    async fn refuses_a_baseline_that_the_tables_contradict() {
        let url = create_empty_database("migration_baseline").await;
        assert!(matches!(
            run(&url, MigrationCommand::Baseline(1)).await.0,
            Err(MigrationError::UnknownVersion(1))
        ));
        assert!(matches!(
            run(&url, MigrationCommand::Baseline(BASELINE)).await.0,
            Err(MigrationError::MissingTables(_))
        ));
        drop_database(&url).await;
    }

    #[tokio::test]
    async fn a_server_only_misses_what_it_knows() {
        let url = create_empty_database("migration_unapplied").await;
        let database = MySqlPool::connect(url.as_str()).await.unwrap();
        let count = MIGRATIONS.iter().count();
        assert_eq!(unapplied_migrations(&database).await.unwrap().len(), count);
        run(&url, MigrationCommand::Apply).await.0.unwrap();
        let newer =
            "INSERT INTO hub_migration (version, description, success, checksum, execution_time) VALUES (99990101000000, '', 1, '', 0)";
        raw_sql(newer).execute(&database).await.unwrap();
        assert_eq!(unapplied_migrations(&database).await.unwrap(), Vec::<String>::new());

        let last = MIGRATIONS.iter().last().unwrap();
        let undo = format!("UPDATE hub_migration SET success = 0 WHERE version = {}", last.version);
        raw_sql(AssertSqlSafe(undo)).execute(&database).await.unwrap();
        assert_eq!(unapplied_migrations(&database).await.unwrap(), [name(last)]);
        let (result, _) = run(&url, MigrationCommand::Apply).await;
        assert!(matches!(result, Err(MigrationError::Unfinished(version)) if version == last.version));
        database.close().await;
        drop_database(&url).await;
    }

    #[test]
    fn files_follow_the_rules() {
        let mut versions = BTreeSet::new();
        for migration in MIGRATIONS.iter() {
            let name = name(migration);
            assert!(versions.insert(migration.version), "{name}: another file has the same number");
            assert_eq!(migration.version.to_string().len(), 14, "{name}: the number is a date and a time");
            let app = migration.description.split(' ').next().unwrap();
            assert!(APPS.contains(&app), "{name}: the name starts with the application");
            if app != "hub" {
                let prefix = format!("{app}_");
                assert!(
                    created_tables(migration).all(|table| table.starts_with(&prefix)),
                    "{name}: tables start with {prefix}"
                );
            }
            // MySQL cannot undo a file that fails halfway, which only matters for tables that are in use.
            if created_tables(migration).next().is_none() {
                assert_eq!(migration.sql.as_str().matches(';').count(), 1, "{name}: a change is one statement");
            }
        }
        let names: Vec<_> = MIGRATIONS.iter().map(|migration| format!("{}.sql", name(migration))).collect();
        for check in CHECKS.files() {
            let name = check.path().to_str().unwrap();
            assert!(
                names.iter().any(|migration| migration == name),
                "{name}: there is no such migration"
            );
        }
    }
}
