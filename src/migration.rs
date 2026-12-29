use std::{
    collections::BTreeSet,
    io::{self, Write},
    sync::LazyLock,
    time::Duration,
};

use include_dir::{Dir, include_dir};
use regex::Regex;
use sqlx::{
    Connection, Executor, MySqlConnection, MySqlExecutor, MySqlPool,
    migrate::{MigrateError, Migration, Migrator},
    query, query_as, query_scalar,
};
use tokio::time::sleep;

use crate::{database::error_number, error::LOCK_WAIT_TIMEOUT};

/// Every change to the structure of the database, in the order in which they are applied. An earlier version of the server has to be
/// able to replace a later one, so what it does not know is no obstacle.
static MIGRATIONS: LazyLock<Migrator> = LazyLock::new(|| {
    let mut migrations = sqlx::migrate!();
    migrations.set_ignore_missing(true);
    migrations
});
/// Queries that find what keeps the migration of the same name from being applied. Each row they return describes one problem.
static CHECKS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/database/checks");

/// Changing a table waits for the transactions that use it, and all later requests wait for the change. So it soon gives up, lets them
/// go on, and tries again.
const WAIT_FOR_TABLE: &str = if cfg!(test) {
    "SET SESSION lock_wait_timeout = 1"
} else {
    "SET SESSION lock_wait_timeout = 3"
};
const PAUSE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
const ATTEMPTS: u32 = if cfg!(test) { 3 } else { 10 };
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
    #[error("다른 곳에서 마이그레이션을 실행하고 있습니다. 끝난 뒤에 다시 실행하세요")]
    AlreadyRunning,
    #[error("기준은 첫 파일의 번호 {0} 만 적을 수 있습니다. 그 뒤의 변경이 이미 있는지는 migrate --check 가 알려 줍니다")]
    NotTheFirst(i64),
    #[error("그 번호까지 적용했다면 있어야 할 표가 없습니다: {0}")]
    MissingTables(String),
    #[error(
        "{0} 번이 중간에 멈췄습니다. 그 파일이 한 일을 SHOW CREATE TABLE 로 확인하세요. 모두 적용됐으면 hub_migration 에서 이 행의 \
         success 를 1 로 고치고, 하나도 적용되지 않았으면 행을 지웁니다. 일부만 적용됐으면 남은 문장을 직접 실행한 뒤 1 로 고칩니다. 표와 \
         열을 지울 필요는 없습니다"
    )]
    Unfinished(i64),
    #[error("먼저 정리할 것이 {0}건 있어 아무것도 바꾸지 않았습니다")]
    Blocked(usize),
}

type Result<T, E = MigrationError> = std::result::Result<T, E>;

/// Brings the structure of a database up to date, or shows what that would take.
pub async fn migrate(database_url: &str, command: MigrationCommand, output: impl Write) -> Result<()> {
    let mut connection = MySqlConnection::connect(database_url).await?;
    connection.execute(WAIT_FOR_TABLE).await?;
    take_turn(&mut connection).await?;
    let result = match command {
        MigrationCommand::Apply => apply(&mut connection, output).await,
        MigrationCommand::Check => check(&mut connection, output).await,
        MigrationCommand::Baseline(version) => baseline(&mut connection, version, output).await,
    };
    // The database notices a while after the end of a connection that its locks are free, and somebody may try again at once.
    let released = connection.execute("DO RELEASE_ALL_LOCKS()").await;
    result?;
    released?;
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

/// Keeps others from changing the structure until the locks of the connection are released. What they are doing would look like
/// something that broke off.
async fn take_turn(connection: &mut MySqlConnection) -> Result<()> {
    // Locks belong to the whole database server, which other databases of a hub may share.
    let taken: Option<i64> = query_scalar("SELECT GET_LOCK(CONCAT('migrate:', SHA2(DATABASE(), 224)), 0)")
        .fetch_one(connection)
        .await?;
    if taken == Some(1) {
        Ok(())
    } else {
        Err(MigrationError::AlreadyRunning)
    }
}

async fn apply(connection: &mut MySqlConnection, mut output: impl Write) -> Result<()> {
    tell_of_unknown(connection, &mut output).await?;
    let missing = missing(connection).await?;
    let problems = problems(connection, &missing).await?;
    if !problems.is_empty() {
        return report(&problems, output);
    }
    for migration in &missing {
        writeln!(output, "적용: {}", name(migration))?;
        apply_one(connection, migration).await?;
    }
    // Also notices files that were changed after they had been applied.
    MIGRATIONS.run(&mut *connection).await?;
    writeln!(output, "DB 의 구조가 최신입니다.")?;
    Ok(())
}

/// Applies a migration, and tries again when a transaction was in the way for too long.
async fn apply_one(connection: &mut MySqlConnection, migration: &Migration) -> Result<()> {
    for attempt in 1.. {
        let Err(error) = MIGRATIONS.run_to(migration.version, &mut *connection).await else {
            break;
        };
        let MigrateError::ExecuteMigration(cause, _) = &error else {
            return Err(error.into());
        };
        // Without an answer of the database, the change may have been made.
        if cause.as_database_error().is_none() || !has_changed_nothing(connection, migration).await? {
            return Err(error.into());
        }
        query("DELETE FROM hub_migration WHERE version = ? AND success = FALSE")
            .bind(migration.version)
            .execute(&mut *connection)
            .await?;
        if error_number(cause) != Some(LOCK_WAIT_TIMEOUT) || attempt == ATTEMPTS {
            return Err(error.into());
        }
        sleep(PAUSE).await;
    }
    Ok(())
}

/// Whether nothing is left of a migration that the database refused. A single statement is carried out as a whole or not at all.
async fn has_changed_nothing(connection: &mut MySqlConnection, migration: &Migration) -> sqlx::Result<bool> {
    if created_tables(migration).next().is_none() {
        return Ok(migration.sql.as_str().matches(';').count() == 1);
    }
    let existing = tables(connection).await?;
    Ok(!created_tables(migration).any(|table| existing.contains(table)))
}

/// Tells which migrations only a later version of the server knows.
async fn tell_of_unknown(connection: &mut MySqlConnection, mut output: impl Write) -> Result<()> {
    for (version, _) in recorded(connection).await? {
        if !MIGRATIONS.version_exists(version) {
            writeln!(output, "이 이미지가 모르는 번호가 이미 적용돼 있습니다: {version}")?;
        }
    }
    Ok(())
}

async fn check(connection: &mut MySqlConnection, mut output: impl Write) -> Result<()> {
    tell_of_unknown(connection, &mut output).await?;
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
    let first = MIGRATIONS.iter().next().expect("there is a first migration");
    if version != first.version {
        return Err(MigrationError::NotTheFirst(first.version));
    }
    if !recorded(&mut *connection).await?.is_empty() {
        return Err(MigrationError::AlreadyRecorded);
    }
    let existing = tables(connection).await?;
    let absent: Vec<_> = created_tables(first).filter(|table| !existing.contains(*table)).collect();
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
    let parts = parts_of_tables(connection).await?;
    let mut problems = Vec::new();
    for migration in missing {
        let name = name(migration);
        let made_before = created_tables(migration).filter(|table| existing.contains(*table));
        problems.extend(made_before.map(|table| format!("{name}: {table} 표가 이미 있습니다")));
        let added_before = added_parts(migration).into_iter().filter(|part| parts.contains(part));
        problems.extend(added_before.map(|part| format!("{name}: {part} 가 이미 있습니다")));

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

/// The columns, indexes and constraints of all tables, as in `posts.title`.
async fn parts_of_tables(connection: &mut MySqlConnection) -> sqlx::Result<BTreeSet<String>> {
    let names = query_scalar(
        "SELECT CONCAT(TABLE_NAME, '.', COLUMN_NAME) FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE()
         UNION SELECT CONCAT(TABLE_NAME, '.', INDEX_NAME) FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = DATABASE()
         UNION SELECT CONCAT(TABLE_NAME, '.', CONSTRAINT_NAME) FROM information_schema.TABLE_CONSTRAINTS WHERE TABLE_SCHEMA = DATABASE()",
    );
    Ok(names.fetch_all(connection).await?.into_iter().collect())
}

/// What a migration adds to tables that are there already, in the same form.
fn added_parts(migration: &Migration) -> Vec<String> {
    let added = Regex::new(r"ADD (?:COLUMN|CONSTRAINT|(?:UNIQUE )?(?:INDEX|KEY)) `(\w+)`").expect("the pattern is valid");
    let statements = migration.sql.as_str().split("ALTER TABLE `").skip(1);
    statements
        .filter_map(|statement| statement.split_once('`'))
        .flat_map(|(table, changes)| added.captures_iter(changes).map(move |found| format!("{table}.{}", &found[1])))
        .collect()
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
    const APPS: [&str; 8] = ["hub", "memo", "trender", "luck", "lazy", "iidx", "trip", "rbms"];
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
        for version in [1, BASELINE + 100, 99_990_101_000_000] {
            let (result, _) = run(&url, MigrationCommand::Baseline(version)).await;
            assert!(matches!(result, Err(MigrationError::NotTheFirst(BASELINE))), "{result:?}");
        }
        assert!(matches!(
            run(&url, MigrationCommand::Baseline(BASELINE)).await.0,
            Err(MigrationError::MissingTables(_))
        ));
        drop_database(&url).await;
    }

    #[tokio::test]
    async fn notices_what_somebody_added_by_hand() {
        let (url, mut connection) = create_previous_database("migration_by_hand").await;
        let changes = "
            ALTER TABLE comments ADD COLUMN moderated_at datetime NULL;
            ALTER TABLE posts ADD COLUMN create_key varchar(36) NULL, ADD CONSTRAINT uq_posts_create_key UNIQUE (create_key);
            ALTER TABLE tags ADD CONSTRAINT uq_tags_tag UNIQUE (tag);
        ";
        raw_sql(changes).execute(&mut connection).await.unwrap();
        run(&url, MigrationCommand::Baseline(BASELINE)).await.0.unwrap();
        for command in [MigrationCommand::Check, MigrationCommand::Apply] {
            let (result, output) = run(&url, command).await;
            assert!(matches!(result, Err(MigrationError::Blocked(4))), "{output}");
            for part in [
                "comments.moderated_at",
                "posts.create_key",
                "posts.uq_posts_create_key",
                "tags.uq_tags_tag",
            ] {
                assert!(output.contains(&format!("{part} 가 이미 있습니다")), "{output}");
            }
        }
        assert_eq!(recorded(&mut connection).await.unwrap().len(), 1);
        drop_database(&url).await;
    }

    #[tokio::test]
    async fn waits_for_a_table_in_turns_and_leaves_no_trace_when_it_gives_up() {
        let (url, mut connection) = create_previous_database("migration_waiting").await;
        run(&url, MigrationCommand::Baseline(BASELINE)).await.0.unwrap();
        connection.execute("BEGIN").await.unwrap();
        connection.execute("SELECT 1 FROM comments").await.unwrap();
        let (result, _) = run(&url, MigrationCommand::Apply).await;
        let Err(MigrationError::Migration(MigrateError::ExecuteMigration(cause, _))) = result else {
            panic!("{result:?}");
        };
        assert_eq!(error_number(&cause), Some(LOCK_WAIT_TIMEOUT));
        assert_eq!(recorded(&mut connection).await.unwrap(), BTreeSet::from([(BASELINE, true)]));

        let release = async {
            sleep(PAUSE + PAUSE / 2).await;
            connection.execute("ROLLBACK").await.unwrap();
        };
        let ((result, output), ()) = tokio::join!(run(&url, MigrationCommand::Apply), release);
        result.unwrap();
        assert_eq!(output.matches("hub_comment_moderation").count(), 1, "{output}");
        assert_eq!(recorded(&mut connection).await.unwrap().len(), MIGRATIONS.iter().count());
        drop_database(&url).await;
    }

    #[tokio::test]
    async fn only_one_changes_the_structure_at_a_time() {
        let url = create_empty_database("migration_turns").await;
        let (first, second, third) = tokio::join!(
            run(&url, MigrationCommand::Apply),
            run(&url, MigrationCommand::Apply),
            run(&url, MigrationCommand::Apply)
        );
        let results = [first.0, second.0, third.0];
        assert!(results.iter().any(Result::is_ok), "{results:?}");
        for result in results {
            assert!(matches!(result, Ok(()) | Err(MigrationError::AlreadyRunning)), "{result:?}");
        }
        run(&url, MigrationCommand::Apply).await.0.unwrap();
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
        for command in [MigrationCommand::Check, MigrationCommand::Apply] {
            let (result, output) = run(&url, command).await;
            result.unwrap();
            assert!(output.contains("99990101000000"), "{output}");
        }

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
