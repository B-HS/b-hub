use std::time::Duration;

use sqlx::{
    AssertSqlSafe, Connection, MySqlPool,
    mysql::{MySqlDatabaseError, MySqlPoolOptions},
    raw_sql,
};

/// How much of the database one part of the server may use, so that the others keep working when it is slow.
struct Limits {
    connections: u32,
    /// When the database gives up a query that only reads. Without a limit, one that nobody waits for anymore keeps its connection.
    query: Duration,
    /// How long a request waits for a free connection.
    acquire: Duration,
}

const CORE: Limits = Limits::new(12, 10, 5);
const RBMS: Limits = Limits::new(6, 4, 3);
const TRIP: Limits = Limits::new(5, 5, 3);
const IIDX: Limits = Limits::new(4, 5, 3);
const MEMO: Limits = Limits::new(6, 5, 3);
const SMALL: Limits = Limits::new(2, 5, 3);
const JOBS: Limits = Limits::new(3, 120, 30);

/// How long a statement waits for a row that another transaction has locked.
const LOCK_WAIT: Duration = Duration::from_secs(5);
/// Connections idle for longer are checked before use, which costs an extra round trip.
const TRUSTED_IDLE_TIME: Duration = Duration::from_secs(5);

impl Limits {
    const fn new(connections: u32, query_seconds: u64, acquire_seconds: u64) -> Self {
        Self {
            connections,
            query: Duration::from_secs(query_seconds),
            // Many tests at once leave a new connection waiting for longer than anybody would.
            acquire: Duration::from_secs(if cfg!(test) { 60 } else { acquire_seconds }),
        }
    }
}

/// The connections of the applications and the scheduled jobs. Everything else shares those of [`core`].
#[derive(Clone)]
pub struct AppDatabases {
    pub rbms: MySqlPool,
    pub trip: MySqlPool,
    pub iidx: MySqlPool,
    /// Not for an application, but lists of memos can take long, and nobody should wait for them to sign in.
    pub memo: MySqlPool,
    /// For applications that rarely need the database, which are lazy and luck.
    pub small: MySqlPool,
    pub jobs: MySqlPool,
}

impl AppDatabases {
    pub fn new(database_url: &str) -> sqlx::Result<Self> {
        Ok(Self {
            rbms: connect(database_url, &RBMS)?,
            trip: connect(database_url, &TRIP)?,
            iidx: connect(database_url, &IIDX)?,
            memo: connect(database_url, &MEMO)?,
            small: connect(database_url, &SMALL)?,
            jobs: connect(database_url, &JOBS)?,
        })
    }
}

/// The connections of the hub itself, such as those for signing in.
pub fn core(database_url: &str) -> sqlx::Result<MySqlPool> {
    connect(database_url, &CORE)
}

/// Prepares connections to the database, which are opened when they are needed.
fn connect(database_url: &str, limits: &Limits) -> sqlx::Result<MySqlPool> {
    // Sent as text, so that opening a connection takes a single round trip more.
    let set_limits = format!(
        "SET SESSION max_execution_time = {}, innodb_lock_wait_timeout = {}",
        limits.query.as_millis(),
        LOCK_WAIT.as_secs()
    );
    MySqlPoolOptions::new()
        .max_connections(limits.connections)
        .acquire_timeout(limits.acquire)
        .after_connect(move |connection, _| {
            let set_limits = raw_sql(AssertSqlSafe(set_limits.clone()));
            Box::pin(async move {
                set_limits.execute(connection).await?;
                Ok(())
            })
        })
        .test_before_acquire(false)
        .before_acquire(|connection, metadata| {
            Box::pin(async move {
                if metadata.idle_for > TRUSTED_IDLE_TIME {
                    connection.ping().await?;
                }
                Ok(true)
            })
        })
        .connect_lazy(database_url)
}

/// The number that MySQL gives an error. It is more exact than the SQLSTATE, which many errors share.
pub fn error_number(error: &sqlx::Error) -> Option<u16> {
    let error = error.as_database_error()?.try_downcast_ref::<MySqlDatabaseError>()?;
    Some(error.number())
}

#[cfg(test)]
mod tests {
    use sqlx::query;
    use tokio::time::timeout;

    use super::*;
    use crate::testing::local_database_url;

    /// Counts for much longer than any test waits.
    const SLOW_QUERY: &str = "
        WITH RECURSIVE n AS (SELECT 1 AS i UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
        SELECT COUNT(*) FROM n AS a, n AS b, n AS c, n AS d WHERE a.i + b.i + c.i + d.i = 0
    ";
    const QUERY_INTERRUPTED: u16 = 3024;

    fn single_connection() -> MySqlPool {
        let limits = Limits {
            connections: 1,
            query: Duration::from_millis(500),
            acquire: Duration::from_secs(5),
        };
        connect(local_database_url().as_str(), &limits).unwrap()
    }

    #[tokio::test]
    async fn an_abandoned_query_gives_its_connection_back() {
        let database = single_connection();
        // The first connection is opened before, so that the query is what the time is spent on.
        query("SELECT 1").execute(&database).await.unwrap();
        let abandoned = timeout(Duration::from_millis(100), query(SLOW_QUERY).execute(&database)).await;
        assert!(abandoned.is_err());
        query("SELECT 1").execute(&database).await.unwrap();
    }

    #[tokio::test]
    async fn a_slow_query_ends_with_an_error() {
        let error = query(SLOW_QUERY).execute(&single_connection()).await.unwrap_err();
        assert_eq!(error_number(&error), Some(QUERY_INTERRUPTED));
    }

    #[tokio::test]
    async fn every_part_has_its_limits() {
        let url = local_database_url();
        let apps = AppDatabases::new(url.as_str()).unwrap();
        for (database, connections, milliseconds) in [
            (core(url.as_str()).unwrap(), 12, 10_000),
            (apps.rbms, 6, 4000),
            (apps.trip, 5, 5000),
            (apps.iidx, 4, 5000),
            (apps.memo, 6, 5000),
            (apps.small, 2, 5000),
            (apps.jobs, 3, 120_000),
        ] {
            assert_eq!(database.options().get_max_connections(), connections);
            let limits: (u64, u64) = sqlx::query_as("SELECT @@max_execution_time, @@innodb_lock_wait_timeout")
                .fetch_one(&database)
                .await
                .unwrap();
            assert_eq!(limits, (milliseconds, 5));
        }
    }
}
