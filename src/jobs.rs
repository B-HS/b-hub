use std::{panic::AssertUnwindSafe, sync::Arc};

use chrono::TimeDelta;
use futures_util::{FutureExt, future::BoxFuture};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{Connection, MySqlConnection, MySqlPool, query, query_as, query_scalar, types::Json};
use strum::IntoStaticStr;

use crate::{
    AppState,
    background::Background,
    domain::Domain,
    error::{AppError, ErrorReport, Result},
    logs::{Logs, NewLogEvent, Severity},
    panic,
    switch::{Mode, Switches},
    time::Timestamp,
    token,
};

const PANIC: &str = "PANIC";
const JOB_FAILED: &str = "JOB_FAILED";
const RETENTION: TimeDelta = TimeDelta::days(90);
/// How many records one run deletes at most. Many more than a day adds.
const DELETED_RECORDS: u32 = 10_000;
/// For jobs that run once a day.
pub const DAILY: Option<TimeDelta> = Some(TimeDelta::hours(25));

pub type Work = fn(AppState) -> BoxFuture<'static, Result<Value>>;

/// Work that something outside of the server starts at certain times.
#[derive(Clone, Copy)]
pub struct Job {
    /// The part of the server that it belongs to. The jobs of an application that is not on are skipped.
    pub domain: Domain,
    pub name: &'static str,
    /// How long it may go without a success. Missing for jobs that nobody starts regularly.
    pub overdue_after: Option<TimeDelta>,
    pub run: Work,
    /// Answers like `run` would if it took everything at once, but changes nothing.
    pub preview: Work,
}

/// How starting a job went.
pub enum Run {
    Finished(Value),
    /// The failure is already in the log.
    Failed(AppError),
    Skipped(Skip),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    AlreadyRunning,
    SwitchedOff,
}

#[derive(Clone, Copy, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum Status {
    Running,
    Succeeded,
    Failed,
    /// The server ended before the job did.
    Interrupted,
}

impl Status {
    fn name(self) -> &'static str {
        self.into()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStatus {
    domain: &'static str,
    pub name: &'static str,
    is_overdue: bool,
    last_succeeded_at: Option<Timestamp>,
    last_run: Option<JobRun>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JobRun {
    status: String,
    started_at: Timestamp,
    finished_at: Option<Timestamp>,
    result: Option<Json<Value>>,
    error_code: Option<String>,
}

/// Runs scheduled jobs, each of them once at a time, and records how they went.
#[derive(Clone)]
pub struct Jobs {
    database: MySqlPool,
    background: Background,
    logs: Logs,
    switches: Switches,
    /// Shared with whatever starts the jobs.
    secret: Option<Arc<str>>,
}

/// The right to run a job, which no other server has meanwhile. The database takes it back when the connection ends, so a server that
/// crashed does not keep it.
struct Turn {
    connection: MySqlConnection,
    lock: String,
}

impl Turn {
    async fn take(database: &MySqlPool, job: &Job) -> sqlx::Result<Option<Self>> {
        // Jobs need the connections of the pool for their work, and could otherwise wait for each other.
        let mut connection = database.acquire().await?.detach();
        // Locks belong to the whole database server, which other databases of a hub may share.
        let lock = query_scalar!(
            r#"SELECT CONCAT('job:', SHA2(CONCAT_WS('/', DATABASE(), ?, ?), 224)) AS "lock!: String""#,
            job.domain.name(),
            job.name
        )
        .fetch_one(&mut connection)
        .await?;
        let is_taken = query_scalar!("SELECT GET_LOCK(?, 0)", lock).fetch_one(&mut connection).await?;
        if is_taken == Some(1) {
            return Ok(Some(Self { connection, lock }));
        }
        connection.close().await?;
        Ok(None)
    }

    async fn give_back(mut self) -> sqlx::Result<()> {
        query_scalar!("SELECT RELEASE_LOCK(?)", self.lock)
            .fetch_one(&mut self.connection)
            .await?;
        self.connection.close().await
    }
}

impl Jobs {
    pub fn new(database: MySqlPool, background: Background, logs: Logs, switches: Switches, secret: Option<String>) -> Self {
        Self {
            database,
            background,
            logs,
            switches,
            secret: secret.map(Into::into),
        }
    }

    pub fn is_scheduler(&self, secret: &str) -> bool {
        self.secret
            .as_deref()
            .is_some_and(|expected| token::is_same_secret(secret, expected))
    }

    /// Runs a job to its end, even when whoever started it does not wait that long.
    pub async fn run(&self, job: &Job, state: &AppState) -> Result<Run> {
        if self.switches.mode(job.domain).await != Mode::On {
            return Ok(Run::Skipped(Skip::SwitchedOff));
        }
        let (jobs, job, work) = (self.clone(), *job, (job.run)(state.clone()));
        self.background
            .complete(job.name, async move { jobs.run_alone(&job, work).await })
            .await
    }

    async fn run_alone(&self, job: &Job, work: BoxFuture<'static, Result<Value>>) -> Result<Run> {
        let Some(turn) = Turn::take(&self.database, job).await? else {
            return Ok(Run::Skipped(Skip::AlreadyRunning));
        };
        let id = self.begin(job).await?;
        let (error, report) = match AssertUnwindSafe(work).catch_unwind().await {
            Ok(Ok(result)) => {
                self.end(id, job, Status::Succeeded, Some(&result), None).await;
                release(turn).await;
                return Ok(Run::Finished(result));
            }
            Ok(Err(error)) => {
                let report = error.report();
                (error, report)
            }
            Err(panic) => {
                let description = format!("panicked: {}", panic::message(&*panic));
                (
                    AppError::InternalError(description.clone().into()),
                    ErrorReport { code: PANIC, description },
                )
            }
        };
        self.record_failure(job, &report);
        self.end(id, job, Status::Failed, None, Some(report.code)).await;
        release(turn).await;
        Ok(Run::Failed(error))
    }

    /// Records that a job started. An earlier run that is still recorded as running cannot be, because only one has the turn.
    async fn begin(&self, job: &Job) -> sqlx::Result<u64> {
        let now = Timestamp::now();
        query!(
            "UPDATE job_run SET status = ?, finished_at = ? WHERE domain = ? AND name = ? AND status = ?",
            Status::Interrupted.name(),
            now,
            job.domain.name(),
            job.name,
            Status::Running.name()
        )
        .execute(&self.database)
        .await?;
        let added = query!(
            "INSERT INTO job_run (domain, name, status, started_at) VALUES (?, ?, ?, ?)",
            job.domain.name(),
            job.name,
            Status::Running.name(),
            now
        );
        Ok(added.execute(&self.database).await?.last_insert_id())
    }

    /// The job is over, so nothing changes for whoever started it when this fails.
    async fn end(&self, id: u64, job: &Job, status: Status, result: Option<&Value>, error_code: Option<&str>) {
        let ended = query!(
            "UPDATE job_run SET status = ?, finished_at = ?, result = ?, error_code = ? WHERE id = ?",
            status.name(),
            Timestamp::now(),
            result.map(Json) as _,
            error_code,
            id
        );
        if let Err(error) = ended.execute(&self.database).await {
            tracing::error!(%error, job = job.name, "the end of a job could not be recorded");
        }
    }

    fn record_failure(&self, job: &Job, report: &ErrorReport) {
        tracing::warn!(job = job.name, reason = report.description, "a job failed");
        self.logs.record_later(NewLogEvent {
            service: job.domain.service(),
            error_code: JOB_FAILED.to_owned(),
            error_description: Some(format!("{}: {}", job.name, report.description)),
            severity: Severity::Error as i16,
            source: Some("server".to_owned()),
            details: Some(json!({ "job": job.name, "code": report.code })),
            ..NewLogEvent::default()
        });
    }

    pub async fn statuses(&self, jobs: impl Iterator<Item = &Job>) -> sqlx::Result<Vec<JobStatus>> {
        let watched_since: Option<Timestamp> = query_scalar!(r#"SELECT MIN(started_at) AS "at: Timestamp" FROM job_run"#)
            .fetch_one(&self.database)
            .await?;
        let mut statuses = Vec::new();
        for job in jobs {
            let last_run = query_as!(
                JobRun,
                r#"
                SELECT status, started_at AS "started_at: Timestamp", finished_at AS "finished_at: Timestamp",
                       result AS "result: Json<Value>", error_code
                FROM job_run
                WHERE domain = ? AND name = ?
                ORDER BY started_at DESC, id DESC
                LIMIT 1
                "#,
                job.domain.name(),
                job.name
            )
            .fetch_optional(&self.database)
            .await?;
            let last_succeeded_at = query_scalar!(
                r#"
                SELECT finished_at AS "at: Timestamp"
                FROM job_run
                WHERE domain = ? AND name = ? AND status = ?
                ORDER BY started_at DESC
                LIMIT 1
                "#,
                job.domain.name(),
                job.name,
                Status::Succeeded.name()
            )
            .fetch_optional(&self.database)
            .await?
            .flatten();
            // A job that never succeeded is late as soon as the others have been running for long enough.
            let since = last_succeeded_at.or(watched_since);
            let is_late = job
                .overdue_after
                .zip(since)
                .is_some_and(|(limit, since)| since < Timestamp::now() - limit);
            statuses.push(JobStatus {
                domain: job.domain.name(),
                name: job.name,
                is_overdue: is_late && self.switches.mode(job.domain).await == Mode::On,
                last_succeeded_at,
                last_run,
            });
        }
        Ok(statuses)
    }

    pub async fn count_old_runs(&self) -> sqlx::Result<u64> {
        let count = query_scalar!("SELECT COUNT(*) FROM job_run WHERE started_at < ?", Timestamp::now() - RETENTION);
        Ok(count.fetch_one(&self.database).await?.unsigned_abs())
    }

    pub async fn delete_old_runs(&self) -> sqlx::Result<u64> {
        let deleted = query!(
            "DELETE FROM job_run WHERE started_at < ? LIMIT ?",
            Timestamp::now() - RETENTION,
            DELETED_RECORDS
        );
        Ok(deleted.execute(&self.database).await?.rows_affected())
    }
}

impl JobStatus {
    pub fn is_overdue(&self) -> bool {
        self.is_overdue
    }

    pub fn address(&self) -> String {
        format!("{}/{}", self.domain, self.name)
    }
}

/// What a job found or did, for its record and its answer.
pub fn to_result(result: impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(result)?)
}

async fn release(turn: Turn) {
    if let Err(error) = turn.give_back().await {
        tracing::warn!(%error, "the turn of a job could not be given back");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::sleep;

    use super::*;
    use crate::testing::{TestServer, config};

    const SLOW: Job = job(Domain::Blog, "slow", |state| {
        async move {
            sqlx::query("SELECT SLEEP(1)").execute(&state.database).await?;
            Ok(json!({ "done": 1 }))
        }
        .boxed()
    });

    const fn job(domain: Domain, name: &'static str, run: Work) -> Job {
        Job {
            domain,
            name,
            overdue_after: DAILY,
            run,
            preview: run,
        }
    }

    fn quick(domain: Domain, name: &'static str) -> Job {
        job(domain, name, |_| async { Ok(json!({ "done": 1 })) }.boxed())
    }

    /// The name, status and error of every run.
    async fn runs(database: &MySqlPool) -> Vec<(String, String, Option<String>)> {
        let rows = sqlx::query_as("SELECT name, status, error_code FROM job_run ORDER BY id");
        rows.fetch_all(database).await.unwrap()
    }

    fn run(name: &str, status: &str, error_code: Option<&str>) -> (String, String, Option<String>) {
        (name.to_owned(), status.to_owned(), error_code.map(str::to_owned))
    }

    #[tokio::test]
    async fn runs_a_job_once_at_a_time_on_all_servers() {
        let server = TestServer::start("jobs_overlap").await;
        let state = server.state.clone();
        let other = AppState::new(config(server.database_url.to_string())).await.unwrap();
        let other_job = quick(Domain::Drive, SLOW.name);
        let (first, second, third, unrelated) = tokio::join!(
            state.jobs.run(&SLOW, &state),
            state.jobs.run(&SLOW, &state),
            other.jobs.run(&SLOW, &other),
            other.jobs.run(&other_job, &other),
        );
        let outcomes = [first, second, third].map(Result::unwrap);
        let finished = outcomes.iter().filter(|run| matches!(run, Run::Finished(_))).count();
        let skipped = outcomes
            .iter()
            .filter(|run| matches!(run, Run::Skipped(Skip::AlreadyRunning)))
            .count();
        assert_eq!((finished, skipped), (1, 2));
        assert!(matches!(unrelated.unwrap(), Run::Finished(_)));
        // It is free again right away.
        assert!(matches!(other.jobs.run(&SLOW, &other).await.unwrap(), Run::Finished(_)));
        assert_eq!(runs(&server.database).await, vec![run("slow", "succeeded", None); 3]);
        server.stop().await;
    }

    #[tokio::test]
    async fn goes_on_when_nobody_waits_any_more() {
        let server = TestServer::start("jobs_abandoned").await;
        let state = server.state.clone();
        let has_started = async {
            while runs(&server.database).await.is_empty() {
                sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            _ = state.jobs.run(&SLOW, &state) => panic!("nobody has left"),
            () = has_started => {}
        }
        assert_eq!(runs(&server.database).await, [run("slow", "running", None)]);
        server.settle().await;
        assert_eq!(runs(&server.database).await, [run("slow", "succeeded", None)]);
        server.stop().await;
    }

    #[tokio::test]
    async fn records_failures_and_panics() {
        let server = TestServer::start("jobs_failure").await;
        let state = server.state.clone();
        let failing = job(Domain::Mail, "failing", |_| async { Err(AppError::ServiceNotConfigured) }.boxed());
        let panicking = job(Domain::Blog, "panicking", |_| async { panic!("on purpose") }.boxed());
        for job in [failing, panicking, panicking] {
            assert!(matches!(state.jobs.run(&job, &state).await.unwrap(), Run::Failed(_)));
        }
        server.settle().await;
        assert_eq!(
            runs(&server.database).await,
            [
                run("failing", "failed", Some("SERVICE_NOT_CONFIGURED")),
                run("panicking", "failed", Some("PANIC")),
                run("panicking", "failed", Some("PANIC")),
            ]
        );
        let events: Vec<(String, String)> =
            sqlx::query_as("SELECT service, error_description FROM log_events WHERE error_code = 'JOB_FAILED' ORDER BY service DESC")
                .fetch_all(&server.database)
                .await
                .unwrap();
        let panicked = ("b-hub-blog".to_owned(), "panicking: panicked: on purpose".to_owned());
        assert_eq!(events[0].0, "b-hub-mail");
        assert!(events[0].1.starts_with("failing: "));
        assert_eq!(events[1..], [panicked.clone(), panicked]);
        server.stop().await;
    }

    #[tokio::test]
    async fn notices_runs_that_a_server_did_not_survive() {
        let server = TestServer::start("jobs_interrupted").await;
        let left = "INSERT INTO job_run (domain, name, status, started_at) VALUES
            ('blog', 'quick', 'running', NOW()), ('blog', 'other', 'running', NOW())";
        sqlx::query(left).execute(&server.database).await.unwrap();
        let state = server.state.clone();
        state.jobs.run(&quick(Domain::Blog, "quick"), &state).await.unwrap();
        assert_eq!(
            runs(&server.database).await,
            [
                run("quick", "interrupted", None),
                run("other", "running", None),
                run("quick", "succeeded", None),
            ]
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn skips_the_jobs_of_applications_that_are_not_on() {
        let server = TestServer::start("jobs_switch").await;
        let state = server.state.clone();
        let job = quick(Domain::Trip, "quick");
        for mode in ["off", "read_only"] {
            server.switch("trip", mode).await;
            let skipped = state.jobs.run(&job, &state).await.unwrap();
            assert!(matches!(skipped, Run::Skipped(Skip::SwitchedOff)), "{mode}");
        }
        assert_eq!(runs(&server.database).await, []);
        server.switch("trip", "on").await;
        assert!(matches!(state.jobs.run(&job, &state).await.unwrap(), Run::Finished(_)));
        server.stop().await;
    }

    #[tokio::test]
    async fn knows_which_jobs_are_late() {
        let server = TestServer::start("jobs_late").await;
        let jobs = [
            quick(Domain::Blog, "recent"),
            quick(Domain::Blog, "late"),
            quick(Domain::Blog, "failing"),
            quick(Domain::Blog, "never"),
            quick(Domain::Trip, "off"),
            Job {
                overdue_after: None,
                ..quick(Domain::Blog, "irregular")
            },
        ];
        let late = async || {
            let statuses = server.state.jobs.statuses(jobs.iter()).await.unwrap();
            let late = statuses.into_iter().filter(JobStatus::is_overdue);
            late.map(|status| status.name).collect::<Vec<_>>()
        };
        // Nothing is late on a server that has just been set up.
        assert_eq!(late().await, Vec::<&str>::new());
        let history = "INSERT INTO job_run (domain, name, status, started_at, finished_at) VALUES
            ('blog', 'recent', 'succeeded', NOW() - INTERVAL 24 HOUR, NOW() - INTERVAL 24 HOUR),
            ('blog', 'late', 'succeeded', NOW() - INTERVAL 26 HOUR, NOW() - INTERVAL 26 HOUR),
            ('blog', 'failing', 'succeeded', NOW() - INTERVAL 48 HOUR, NOW() - INTERVAL 48 HOUR),
            ('blog', 'failing', 'failed', NOW(), NOW()),
            ('blog', 'irregular', 'succeeded', NOW() - INTERVAL 48 HOUR, NOW() - INTERVAL 48 HOUR)";
        sqlx::query(history).execute(&server.database).await.unwrap();
        assert_eq!(late().await, ["late", "failing", "never"]);
        server.stop().await;
    }
}
