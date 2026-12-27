use axum::{
    Router,
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::FutureExt;
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{blog, drive, iidx, lazy, logs, luck, metrics, rbms, trender, trip};
use crate::{
    AppState,
    access::{action, resource},
    auth,
    domain::Domain,
    error::{AppError, Result},
    extract::{Permitted, Scheduler, ValidQuery},
    jobs::{DAILY, Job, JobStatus, Run, Skip, to_result},
    logs::{NewLogEvent, Severity},
    middleware::Unrecorded,
    response::Success,
    site_session,
    time::Timestamp,
};

const JOB_OVERDUE: &str = "JOB_OVERDUE";

/// Every job. An application adds its own to the list in its module.
const JOBS: [&[Job]; 11] = [
    &drive::JOBS,
    &metrics::JOBS,
    &logs::JOBS,
    &blog::JOBS,
    &trender::JOBS,
    &OWN_JOBS,
    &luck::JOBS,
    &lazy::JOBS,
    &iidx::JOBS,
    &trip::JOBS,
    &rbms::JOBS,
];

const OWN_JOBS: [Job; 2] = [
    Job {
        domain: Domain::Auth,
        name: "purge-expired",
        overdue_after: DAILY,
        run: |state| {
            async move {
                let database = &state.app_databases.jobs;
                to_result(Purge {
                    hub: auth::delete_expired(database).await?,
                    site_sessions_deleted: site_session::delete_expired(database, Timestamp::now() - auth::EXPIRED_GRACE).await?,
                })
            }
            .boxed()
        },
        preview: |state| {
            async move {
                let database = &state.app_databases.jobs;
                to_result(Purge {
                    hub: auth::count_expired(database).await?,
                    site_sessions_deleted: site_session::count_expired(database, Timestamp::now() - auth::EXPIRED_GRACE).await?,
                })
            }
            .boxed()
        },
    },
    Job {
        domain: Domain::Api,
        name: "review-jobs",
        overdue_after: DAILY,
        run: |state| review(state).boxed(),
        preview: |state| {
            async move {
                let overdue = find_overdue(&state).await?;
                to_result(Review {
                    runs_deleted: state.jobs.count_old_runs().await?,
                    overdue,
                })
            }
            .boxed()
        },
    },
];

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(list)).route("/{domain}/{name}", post(start))
}

fn all() -> impl Iterator<Item = &'static Job> {
    JOBS.into_iter().flatten()
}

/// Whoever nobody can be any more, at the hub and at its sites.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Purge {
    #[serde(flatten)]
    hub: auth::Expired,
    site_sessions_deleted: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    runs_deleted: u64,
    overdue: Vec<String>,
}

async fn find_overdue(state: &AppState) -> Result<Vec<String>> {
    // This job is running right now, so it is the only one that cannot be late.
    let others = all().filter(|job| job.name != "review-jobs");
    let statuses = state.jobs.statuses(others).await?;
    Ok(statuses
        .iter()
        .filter(|status| status.is_overdue())
        .map(JobStatus::address)
        .collect())
}

/// Notices jobs that were not started or keep failing, and forgets what ran long ago.
async fn review(state: AppState) -> Result<Value> {
    let overdue = find_overdue(&state).await?;
    if !overdue.is_empty() {
        let event = NewLogEvent {
            service: Domain::Api.service(),
            error_code: JOB_OVERDUE.to_owned(),
            error_description: Some(format!("no success for too long: {}", overdue.join(", "))),
            severity: Severity::Error as i16,
            source: Some("server".to_owned()),
            details: Some(json!({ "jobs": overdue })),
            ..NewLogEvent::default()
        };
        state.logs.record(event).await?;
    }
    to_result(Review {
        runs_deleted: state.jobs.delete_old_runs().await?,
        overdue,
    })
}

async fn list(_: Permitted<resource::Log, action::Read>, State(state): State<AppState>) -> Result<Success<Vec<JobStatus>>> {
    Ok(Success(state.jobs.statuses(all()).await?))
}

/// A misspelled option must not turn a dry run into a real one.
#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    #[serde(default)]
    dry_run: bool,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    dry_run: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped: Option<Skip>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
}

async fn start(
    _: Scheduler,
    State(state): State<AppState>,
    Path((domain, name)): Path<(String, String)>,
    ValidQuery(options): ValidQuery<Options>,
) -> Result<Response> {
    let job = all()
        .find(|job| job.domain.name() == domain && job.name == name)
        .ok_or(AppError::NotFound)?;
    let started = if options.dry_run {
        Started {
            dry_run: true,
            result: Some((job.preview)(state).await?),
            ..Started::default()
        }
    } else {
        match state.jobs.run(job, &state).await? {
            Run::Finished(result) => Started {
                result: Some(result),
                ..Started::default()
            },
            Run::Skipped(reason) => Started {
                skipped: Some(reason),
                ..Started::default()
            },
            Run::Failed(error) => {
                let mut response = error.into_response();
                response.extensions_mut().insert(Unrecorded);
                return Ok(response);
            }
        }
    };
    Ok(Success(started).into_response())
}

/// Runs a job for an address from before all jobs had one in common, and answers as it did then, without what was added to the result.
pub async fn run_for_previous_address(job: &Job, state: &AppState, added: &[&str]) -> Result<Success<Value>> {
    match state.jobs.run(job, state).await? {
        Run::Finished(mut result) => {
            if let Some(result) = result.as_object_mut() {
                result.retain(|name, _| !added.contains(&name.as_str()));
            }
            Ok(Success(result))
        }
        Run::Failed(error) => Err(error),
        Run::Skipped(reason) => Ok(Success(json!({ "skipped": reason }))),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use axum::http::{HeaderMap, HeaderValue};
    use sqlx::{MySqlPool, raw_sql};

    use super::*;
    use crate::testing::{Actor, Answer, CRON_SECRET, TestServer, config};

    const CRONTAB: &str = include_str!("../../deploy/crontab");
    const UPLOAD_SECRET: &str = "test-upload-secret";
    /// Rows that every deletion finds something in, and one of each kind that has to stay.
    const OLD_ROWS: &str = "
        DELETE FROM log_events;
        DELETE FROM api_request_log;
        INSERT INTO log_events (service, error_code, severity, created_at) VALUES
            ('test', 'INFO', 20, NOW() - INTERVAL 8 DAY), ('test', 'INFO', 20, NOW() - INTERVAL 400 DAY),
            ('test', 'INFO', 20, NOW()),
            ('test', 'WARN', 30, NOW() - INTERVAL 8 DAY), ('test', 'WARN', 30, NOW() - INTERVAL 31 DAY),
            ('test', 'ERROR', 40, NOW() - INTERVAL 31 DAY), ('test', 'FATAL', 50, NOW() - INTERVAL 181 DAY);
        INSERT INTO api_request_log (method, path, status_code, created_at) VALUES
            ('GET', '/old', 200, NOW() - INTERVAL 91 DAY), ('GET', '/new', 200, NOW() - INTERVAL 89 DAY);
        DELETE FROM session WHERE expires_at < NOW();
        INSERT INTO session (id, token, user_id, expires_at, updated_at) VALUES
            ('old', 'old', 'test-user-editor', NOW() - INTERVAL 25 HOUR, NOW()),
            ('ended', 'ended', 'test-user-editor', NOW() - INTERVAL 23 HOUR, NOW());
        INSERT INTO site_session (token_hash, site, account_id, expires_at) VALUES
            ('old', 'rbms', 'somebody', NOW() - INTERVAL 25 HOUR), ('ended', 'rbms', 'somebody', NOW() - INTERVAL 23 HOUR);
        DELETE FROM verification;
        INSERT INTO verification (id, identifier, value, expires_at) VALUES
            ('old-1', 'a', '', NOW() - INTERVAL 25 HOUR), ('old-2', 'b', '', NOW() - INTERVAL 400 DAY),
            ('new', 'c', '', NOW() + INTERVAL 5 MINUTE);
        DELETE FROM messages WHERE deleted_at IS NOT NULL;
        INSERT INTO messages (id, userId, body, created_at, updated_at, deleted_at) VALUES
            ('old', 'test-user-editor', '', NOW(), NOW(), NOW() - INTERVAL 31 DAY),
            ('new', 'test-user-editor', '', NOW(), NOW(), NOW() - INTERVAL 29 DAY);
        INSERT INTO job_run (domain, name, status, started_at) VALUES ('blog', 'old', 'succeeded', NOW() - INTERVAL 91 DAY);
    ";

    async fn ask(server: &TestServer, path: &str, secret: &str) -> Answer {
        let secret = HeaderValue::from_str(&format!("Bearer {secret}")).unwrap();
        server
            .post(
                path,
                HeaderMap::from_iter([(axum::http::header::AUTHORIZATION, secret)]),
                Vec::new(),
            )
            .await
    }

    async fn checksums(database: &MySqlPool) -> Vec<(String, Option<i64>)> {
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT CONCAT('`', TABLE_NAME, '`') FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() ORDER BY TABLE_NAME",
        )
        .fetch_all(database)
        .await
        .unwrap();
        let check = format!("CHECKSUM TABLE {}", tables.join(", "));
        sqlx::query_as(sqlx::AssertSqlSafe(check)).fetch_all(database).await.unwrap()
    }

    #[tokio::test]
    async fn a_dry_run_tells_what_would_happen_and_changes_nothing() {
        let server = TestServer::start("jobs_dry_run").await;
        raw_sql(OLD_ROWS).execute(&server.database).await.unwrap();
        let expected = BTreeMap::from([
            (
                "api/purge-logs",
                json!({
                    "infoDeleted": 2, "warnDeleted": 1, "errorDeleted": 1, "requestLogDeleted": 1,
                    "weatherApiLogDeleted": 1, "mailSyncLogDeleted": 2, "mailSyncSessionDeleted": 0,
                }),
            ),
            (
                "auth/purge-expired",
                json!({ "sessionsDeleted": 1, "verificationsDeleted": 2, "siteSessionsDeleted": 1 }),
            ),
            ("blog/purge-messages", json!({ "messagesDeleted": 1, "imagesDeleted": 0 })),
        ]);
        let before = checksums(&server.database).await;
        for (job, result) in &expected {
            let answer = ask(&server, &format!("/api/jobs/{job}?dryRun=true"), CRON_SECRET).await;
            assert_eq!(answer.body["data"], json!({ "dryRun": true, "result": result }), "{job}");
        }
        // These only have to answer here. The tests of the API look at what they do with files.
        for job in ["drive/auto-promote", "drive/clean-uploads", "api/review-jobs"] {
            let answer = ask(&server, &format!("/api/jobs/{job}?dryRun=true"), CRON_SECRET).await;
            assert_eq!(
                (answer.status.as_u16(), &answer.body["data"]["dryRun"]),
                (200, &json!(true)),
                "{job}"
            );
        }
        assert_eq!(checksums(&server.database).await, before);

        for (job, result) in &expected {
            let answer = ask(&server, &format!("/api/jobs/{job}"), CRON_SECRET).await;
            assert_eq!(answer.body["data"], json!({ "dryRun": false, "result": result }), "{job}");
            let answer = ask(&server, &format!("/api/jobs/{job}?dryRun=true"), CRON_SECRET).await;
            let left = answer.body["data"]["result"].as_object().unwrap();
            assert!(left.values().all(|count| count == 0), "{job}: {left:?}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn a_misspelled_option_starts_nothing() {
        let server = TestServer::start("jobs_options").await;
        raw_sql(OLD_ROWS).execute(&server.database).await.unwrap();
        for query in ["dryrun=true", "dry_run=true", "dryRun", "dryRun=1", "dryRun=yes"] {
            let answer = ask(&server, &format!("/api/jobs/api/purge-logs?{query}"), CRON_SECRET).await;
            assert_eq!(answer.status, 400, "{query}");
        }
        for path in ["/api/jobs/api/nothing", "/api/jobs/blog/purge-logs"] {
            assert_eq!(ask(&server, path, CRON_SECRET).await.status, 404, "{path}");
        }
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM job_run WHERE name <> 'old'")
            .fetch_one(&server.database)
            .await
            .unwrap();
        assert_eq!(count, 0);
        server.stop().await;
    }

    #[tokio::test]
    async fn previous_addresses_also_take_the_secret_of_the_upload_server() {
        let mut server = TestServer::start("jobs_secrets").await;
        let mut config = config(server.database_url.to_string());
        config.upload_server_secret = Some(UPLOAD_SECRET.to_owned());
        let state = AppState::new(config).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        server.address = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, crate::router(state)).into_future());
        for (path, secret, status) in [
            ("/api/jobs/drive/auto-promote", CRON_SECRET, 200),
            ("/api/jobs/drive/auto-promote", UPLOAD_SECRET, 401),
            ("/api/jobs/drive/auto-promote", "nope", 401),
            ("/api/drive/lifecycle/auto-promote", CRON_SECRET, 200),
            ("/api/drive/lifecycle/auto-promote", UPLOAD_SECRET, 200),
            ("/api/drive/lifecycle/auto-promote", "nope", 401),
        ] {
            assert_eq!(ask(&server, path, secret).await.status, status, "{path} {secret}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn a_failure_is_recorded_once_and_a_late_job_is_noticed() {
        let server = TestServer::start("jobs_review").await;
        // Tests have no database for metrics.
        let answer = ask(&server, "/api/jobs/api/archive-metrics", CRON_SECRET).await;
        assert_eq!(answer.status, 503);
        assert_eq!(answer.body["error"]["code"], "SERVICE_NOT_CONFIGURED");
        let first = "INSERT INTO job_run (domain, name, status, started_at) VALUES ('blog', 'first', 'succeeded', NOW() - INTERVAL 2 DAY)";
        raw_sql(first).execute(&server.database).await.unwrap();
        let answer = ask(&server, "/api/jobs/drive/auto-promote", CRON_SECRET).await;
        assert_eq!(answer.body["data"]["result"], json!({ "promoted": 0 }));

        let answer = ask(&server, "/api/jobs/api/review-jobs", CRON_SECRET).await;
        let overdue = json!([
            "drive/evict-r2",
            "drive/clean-uploads",
            "api/archive-metrics",
            "api/purge-logs",
            "trender/collect",
            "auth/purge-expired"
        ]);
        assert_eq!(answer.body["data"]["result"], json!({ "runsDeleted": 0, "overdue": overdue }));

        for actor in [Actor::Nobody, Actor::User, Actor::Editor] {
            assert!(
                [401, 403].contains(&server.get(actor, "/api/jobs").await.status.as_u16()),
                "{actor:?}"
            );
        }
        let jobs = server.get(Actor::Operator, "/api/jobs").await.body["data"].clone();
        let find = |name: &str| jobs.as_array().unwrap().iter().find(|job| job["name"] == name).unwrap().clone();
        assert_eq!(jobs.as_array().unwrap().len(), all().count());
        assert_eq!(find("auto-promote")["isOverdue"], false);
        assert_eq!(find("auto-promote")["lastRun"]["result"], json!({ "promoted": 0 }));
        assert_eq!(find("archive-metrics")["lastRun"]["errorCode"], "SERVICE_NOT_CONFIGURED");
        assert_eq!(find("archive-metrics")["isOverdue"], true);
        assert_eq!(find("purge-messages")["isOverdue"], false);

        server.settle().await;
        let events: Vec<String> = sqlx::query_scalar(
            "SELECT error_code FROM log_events WHERE source = 'server' AND error_code IN ('JOB_FAILED', 'JOB_OVERDUE', 'SERVICE_NOT_CONFIGURED') ORDER BY 1",
        )
        .fetch_all(&server.database)
        .await
        .unwrap();
        assert_eq!(events, ["JOB_FAILED", "JOB_OVERDUE"]);
        server.stop().await;
    }

    /// The numbers that a field of a crontab stands for.
    fn numbers(field: &str, end: u32) -> BTreeSet<u32> {
        let parts = field.split(',').flat_map(|part| {
            let (range, step) = part.split_once('/').unwrap_or((part, "1"));
            let (first, last) = match range.split_once('-') {
                Some((first, last)) => (first.parse().unwrap(), last.parse().unwrap()),
                None if range == "*" => (0, end - 1),
                None => (range.parse().unwrap(), range.parse().unwrap()),
            };
            (first..=last).step_by(step.parse().unwrap())
        });
        parts.collect()
    }

    #[test]
    fn the_crontab_starts_every_regular_job_outside_of_the_reserved_time() {
        let mut started = BTreeSet::new();
        for line in CRONTAB.lines().filter(|line| line.contains("run-job.sh") && !line.starts_with('#')) {
            let fields: Vec<_> = line.split_whitespace().collect();
            assert!(line.ends_with("2>&1 | logger -t hub-job"), "{line}");
            started.insert(fields[7].to_owned());
            let is_reserved = numbers(fields[1], 24).contains(&20) && numbers(fields[0], 60).iter().any(|minute| *minute <= 30);
            assert!(!is_reserved, "{line}");
        }
        let regular: BTreeSet<_> = all()
            .filter(|job| job.overdue_after.is_some())
            .map(|job| format!("{}/{}", job.domain.name(), job.name))
            .collect();
        assert_eq!(started, regular);
    }

    #[test]
    fn every_job_has_a_name_of_its_own() {
        // Applications keep their jobs under their own name, and what is recorded has to fit.
        let names: BTreeSet<_> = all().map(|job| (job.domain.name(), job.name)).collect();
        assert_eq!(names.len(), all().count());
        for (app, jobs) in [
            (Domain::Luck, &luck::JOBS[..]),
            (Domain::Lazy, &lazy::JOBS[..]),
            (Domain::Iidx, &iidx::JOBS[..]),
            (Domain::Trip, &trip::JOBS[..]),
            (Domain::Rbms, &rbms::JOBS[..]),
        ] {
            assert!(jobs.iter().all(|job| job.domain == app), "{app:?}");
        }
        assert!(all().all(|job| job.name.len() <= 64));
    }
}
