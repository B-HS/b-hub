//! The queue of questions. Every row belongs to a job: `trip_ai_dispatch` says when it runs, and `trip_ai_job` what the user sees of it.
//!
//! Whoever runs a job takes a lease on it first, so that no two servers ask the same question. An answer costs the user money.

use std::time::Duration;

use chrono::TimeDelta;
use futures_util::{StreamExt, stream};
use serde::Serialize;
use sqlx::{AssertSqlSafe, MySqlConnection, QueryBuilder, query, query_scalar};
use tokio::{select, time::sleep};
use uuid::Uuid;

use super::{
    JobKind, MAX_RUNNING,
    conversation::{Assignment, JobStatus, Writer, add_usage, insert_answer},
    failure::Failure,
    proposal::{Base, Context, insert_proposal, read_answer},
    provider::{self, Answer, Question},
};
use crate::{
    domain::Domain,
    error::AppError,
    sql::push_list,
    switch::{Mode, Switches},
    time::Timestamp,
    trip::{Level, Result, Trip, TripError, error::retry, input::uuid},
};

/// Longer than an answer may take.
const LEASE: TimeDelta = TimeDelta::minutes(10);
const RETRY_DELAY: TimeDelta = TimeDelta::minutes(1);
const MAX_ATTEMPTS: i32 = 4;
/// How long the queue is left alone if nothing in it has a time. Only another server that is ending could leave a job there meanwhile.
const LONGEST_SLEEP: Duration = Duration::from_mins(10);
/// How long a job waits at least that was not begun although its time has come.
const PAUSE: Duration = Duration::from_mins(1);
/// How many jobs one run of the queue takes.
const BATCH_SIZE: u32 = 20;
/// The rows that [`is_due`] accepts. It takes the time twice. A failed row without a next time has ended for good.
const DUE: &str = "(status = 'queued' OR (status = 'failed' AND next_attempt_at <= ?) OR (status = 'sending' AND lease_expires_at <= ?))";
const QUESTION: &str =
    "You answer questions about the provided trip context. Do not claim facts that are not in the context. Keep the answer concise.";
const PROPOSAL: &str = "You are a travel itinerary editor. \
    Return JSON only: {\"changes\":[{\"operation\":\"add|update|delete\",\"dayIndex\":0,\"itemId\":\"optional\",\"timeLabel\":\"optional\",\
    \"title\":\"optional\",\"note\":\"optional\",\"kindId\":\"optional\"}]}. \
    Use the dayIndex, item ids and kind ids of the trip context and never invent them. \
    An add needs timeLabel, title and kindId. An update or a delete needs itemId. \
    Propose only changes requested by the user.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
enum DispatchStatus {
    Queued,
    Sending,
    Sent,
    Failed,
}

struct Dispatch {
    status: DispatchStatus,
    attempts: i32,
    lease_id: Option<String>,
    lease_expires_at: Option<Timestamp>,
    next_attempt_at: Option<Timestamp>,
}

/// The right to run a job until the lease ends.
struct Claim {
    job_id: String,
    lease_id: String,
    attempts: i32,
}

enum Claimed {
    Taken(Claim),
    AlreadyDone,
    /// Somebody else runs it, or its time has not come.
    Busy,
}

/// How running a job went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobOutcome {
    Done,
    /// Nothing was stored. The next run of the queue takes the job if it still has to run.
    Busy,
    Failed,
}

/// What a run of the queue found.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct QueueRun {
    /// Jobs that were given up because they used up their attempts.
    exhausted: usize,
    /// Jobs whose time has come. The run has begun with them, but has not waited for the answers.
    waiting: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetriedJob {
    pub job_id: String,
    conversation_id: String,
}

fn is_due(dispatch: &Dispatch, now: Timestamp) -> bool {
    let has_come = |time: Option<Timestamp>| time.is_some_and(|time| time <= now);
    match dispatch.status {
        DispatchStatus::Queued => true,
        DispatchStatus::Failed => has_come(dispatch.next_attempt_at),
        DispatchStatus::Sending => has_come(dispatch.lease_expires_at),
        DispatchStatus::Sent => false,
    }
}

/// How often a job may fail like this. Failures that end the same way every time stop at once, and an answer of no use gets one more chance.
fn max_attempts(error: &TripError) -> i32 {
    match error.code() {
        "AI_KEY_REQUIRED" | "AI_KEY_REJECTED" | "AI_MODEL_NOT_FOUND" | "AI_NOT_CONFIGURED" | "FORBIDDEN" | "NOT_FOUND" => 1,
        "AI_PROPOSAL_UNREADABLE" | "AI_JOB_FAILED" => 2,
        _ => MAX_ATTEMPTS,
    }
}

/// Everything that a model gets to read, in one message.
fn prompt(assignment: &Assignment, context: &str) -> String {
    let instruction = match assignment.kind {
        JobKind::Question => QUESTION,
        JobKind::Proposal => PROPOSAL,
    };
    let history = assignment.history.iter().map(|said| {
        let writer = match said.role {
            Writer::User => "user",
            Writer::Assistant => "assistant",
        };
        format!("{writer}: {}", said.content)
    });
    let mut lines = vec![
        instruction.to_owned(),
        "Trip context:".to_owned(),
        context.to_owned(),
        "Conversation:".to_owned(),
    ];
    lines.extend(history);
    lines.push(format!("User request: {}", assignment.question));
    lines.join("\n")
}

async fn lock_dispatch(connection: &mut MySqlConnection, job_id: &str) -> sqlx::Result<Option<Dispatch>> {
    sqlx::query_as!(
        Dispatch,
        r#"SELECT status AS "status: DispatchStatus", attempts, lease_id, lease_expires_at, next_attempt_at
           FROM trip_ai_dispatch WHERE job_id = ? FOR UPDATE"#,
        job_id
    )
    .fetch_optional(connection)
    .await
}

/// Locks the row of a job if the lease on it has neither ended nor gone to somebody else.
async fn holds_lease(connection: &mut MySqlConnection, claim: &Claim) -> sqlx::Result<bool> {
    let dispatch = lock_dispatch(connection, &claim.job_id).await?;
    Ok(dispatch.is_some_and(|dispatch| {
        dispatch.status == DispatchStatus::Sending
            && dispatch.lease_id.as_ref() == Some(&claim.lease_id)
            && dispatch.lease_expires_at.is_some_and(|end| end > Timestamp::now())
    }))
}

async fn close_dispatch(connection: &mut MySqlConnection, job_id: &str) -> sqlx::Result<()> {
    query!(
        "UPDATE trip_ai_dispatch
         SET status = 'sent', lease_id = NULL, lease_expires_at = NULL, next_attempt_at = NULL, last_error = NULL, updated_at = ?
         WHERE job_id = ?",
        Timestamp::now(),
        job_id
    )
    .execute(connection)
    .await?;
    Ok(())
}

impl Trip {
    /// Runs a job as soon as the request that has queued it was answered.
    pub fn start_ai_job(&self, job_id: String) {
        let trip = self.clone();
        self.services.background.spawn("trip-ai-job", async move {
            trip.run_ai_job(&job_id).await;
        });
    }

    /// Runs one job of the queue and stores how it went. If the database cannot be reached meanwhile, the job runs again after its lease.
    pub async fn run_ai_job(&self, job_id: &str) -> JobOutcome {
        // An answer that comes after the server has ended is lost, and the next server would ask again.
        if self.services.background.is_closing() {
            return JobOutcome::Busy;
        }
        let Ok(turn) = self.assistant.turns.try_acquire() else {
            return JobOutcome::Busy;
        };
        let outcome = match self.claim(job_id).await {
            Ok(Claimed::Taken(claim)) => {
                let outcome = self.run_claimed(&claim).await;
                drop(turn);
                self.assistant.ended.notify_one();
                outcome
            }
            Ok(Claimed::AlreadyDone) => return JobOutcome::Done,
            Ok(Claimed::Busy) => return JobOutcome::Busy,
            Err(error) => Err(error),
        };
        outcome.unwrap_or_else(|error| {
            tracing::error!(?error, "the state of an AI job was not stored");
            JobOutcome::Failed
        })
    }

    async fn claim(&self, job_id: &str) -> Result<Claimed> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            let dispatch = lock_dispatch(&mut transaction, job_id).await?;
            let job = query!(
                r#"SELECT status AS "status: JobStatus", lease_expires_at FROM trip_ai_job WHERE id = ? FOR UPDATE"#,
                job_id
            );
            let (Some(dispatch), Some(job)) = (dispatch, job.fetch_optional(&mut *transaction).await?) else {
                return Ok(Claimed::Busy);
            };
            if job.status == JobStatus::Done {
                close_dispatch(&mut transaction, job_id).await?;
                transaction.commit().await?;
                return Ok(Claimed::AlreadyDone);
            }
            let now = Timestamp::now();
            let is_running = job.status == JobStatus::Running && job.lease_expires_at.is_some_and(|end| end > now);
            if is_running || !is_due(&dispatch, now) || dispatch.attempts >= MAX_ATTEMPTS {
                return Ok(Claimed::Busy);
            }
            let claim = Claim {
                job_id: job_id.to_owned(),
                lease_id: Uuid::new_v4().to_string(),
                attempts: dispatch.attempts + 1,
            };
            query!(
                "UPDATE trip_ai_dispatch
                 SET status = 'sending', lease_id = ?, lease_expires_at = ?, attempts = ?, last_attempt_at = ?, next_attempt_at = NULL,
                     updated_at = ?
                 WHERE job_id = ?",
                claim.lease_id,
                now + LEASE,
                claim.attempts,
                now,
                now,
                job_id
            )
            .execute(&mut *transaction)
            .await?;
            query!(
                "UPDATE trip_ai_job SET status = 'running', lease_id = ?, lease_expires_at = ?, attempts = ?, error = NULL, updated_at = ?
                 WHERE id = ?",
                claim.lease_id,
                now + LEASE,
                claim.attempts,
                now,
                job_id
            )
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            Ok(Claimed::Taken(claim))
        })
        .await
    }

    async fn run_claimed(&self, claim: &Claim) -> Result<JobOutcome> {
        let mut paid = None;
        match self.answer(claim, &mut paid).await {
            Ok(outcome) => Ok(outcome),
            Err(error) => self.store_failure(claim, &error, paid.as_ref()).await,
        }
    }

    /// Asks the model and stores what it says. `paid` is set as soon as the answer has cost something.
    async fn answer(&self, claim: &Claim, paid: &mut Option<(Assignment, Answer)>) -> Result<JobOutcome> {
        let assignment = self.assignment(&claim.job_id).await?.ok_or(Failure::JobFailed)?;
        let detail = self.detail(&assignment.trip_id, &assignment.user_id).await?;
        let base = Base::of(&detail);
        let context = serde_json::to_string(&Context::of(&detail)).map_err(AppError::from)?;
        let key = self.ai_key(&assignment.user_id, assignment.provider).await?;
        let question = Question {
            provider: assignment.provider,
            key: &key,
            model: &assignment.model,
            effort: assignment.effort,
            prompt: &prompt(&assignment, &context),
        };
        let answer = provider::ask(&self.services.outbound, &question).await?;
        let (assignment, answer) = &*paid.insert((assignment, answer));
        let changes = read_answer(assignment.kind, &answer.text)?;
        retry(async || {
            let mut transaction = self.database().begin().await?;
            if !holds_lease(&mut transaction, claim).await? {
                return Ok(JobOutcome::Busy);
            }
            insert_answer(&mut transaction, &claim.job_id, assignment, answer).await?;
            add_usage(&mut transaction, assignment, answer.usage).await?;
            if let Some(changes) = &changes {
                insert_proposal(&mut transaction, &claim.job_id, &assignment.trip_id, changes, base).await?;
            }
            let now = Timestamp::now();
            query!(
                "UPDATE trip_ai_job
                 SET status = 'done', error = NULL, lease_id = NULL, lease_expires_at = NULL, completed_at = ?, updated_at = ? WHERE id = ?",
                now,
                now,
                claim.job_id
            )
            .execute(&mut *transaction)
            .await?;
            close_dispatch(&mut transaction, &claim.job_id).await?;
            transaction.commit().await?;
            Ok(JobOutcome::Done)
        })
        .await
    }

    async fn store_failure(&self, claim: &Claim, error: &TripError, paid: Option<&(Assignment, Answer)>) -> Result<JobOutcome> {
        let code = Failure::stored(error.code()).code();
        if error.code() == "INTERNAL_ERROR" {
            tracing::error!(?error, "an AI job could not be run");
        }
        let can_retry = claim.attempts < max_attempts(error);
        retry(async || {
            let mut transaction = self.database().begin().await?;
            if !holds_lease(&mut transaction, claim).await? {
                return Ok(JobOutcome::Busy);
            }
            if let Some((assignment, answer)) = paid {
                add_usage(&mut transaction, assignment, answer.usage).await?;
            }
            let now = Timestamp::now();
            query!(
                "UPDATE trip_ai_job SET status = ?, error = ?, lease_id = NULL, lease_expires_at = NULL, updated_at = ? WHERE id = ?",
                if can_retry { JobStatus::Queued } else { JobStatus::Failed },
                (!can_retry).then_some(code),
                now,
                claim.job_id
            )
            .execute(&mut *transaction)
            .await?;
            query!(
                "UPDATE trip_ai_dispatch
                 SET status = 'failed', lease_id = NULL, lease_expires_at = NULL, next_attempt_at = ?, last_error = ?, updated_at = ?
                 WHERE job_id = ?",
                can_retry.then(|| now + RETRY_DELAY),
                code,
                now,
                claim.job_id
            )
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            Ok(JobOutcome::Failed)
        })
        .await
    }

    /// Gives up the jobs that used up their attempts, which happens when servers ended in the middle of them.
    async fn close_exhausted_jobs(&self) -> Result<usize> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            let now = Timestamp::now();
            let sql = format!("SELECT job_id FROM trip_ai_dispatch WHERE {DUE} AND attempts >= {MAX_ATTEMPTS} FOR UPDATE SKIP LOCKED");
            let job_ids: Vec<String> = query_scalar(AssertSqlSafe(sql))
                .bind(now)
                .bind(now)
                .fetch_all(&mut *transaction)
                .await?;
            if job_ids.is_empty() {
                return Ok(0);
            }
            let code = Failure::JobFailed.code();
            let mut jobs =
                QueryBuilder::new("UPDATE trip_ai_job SET status = 'failed', lease_id = NULL, lease_expires_at = NULL, error = ");
            jobs.push_bind(code).push(", updated_at = ").push_bind(now);
            jobs.push(" WHERE status IN ('queued', 'running') AND id IN ");
            push_list(&mut jobs, &job_ids);
            jobs.build().execute(&mut *transaction).await?;
            let mut rows = QueryBuilder::new(
                "UPDATE trip_ai_dispatch
                 SET status = 'failed', lease_id = NULL, lease_expires_at = NULL, next_attempt_at = NULL, last_error = ",
            );
            rows.push_bind(code)
                .push(", updated_at = ")
                .push_bind(now)
                .push(" WHERE job_id IN ");
            push_list(&mut rows, &job_ids);
            rows.build().execute(&mut *transaction).await?;
            transaction.commit().await?;
            Ok(job_ids.len())
        })
        .await
    }

    /// Begins to run the jobs that are waiting, the oldest ones first. An answer can take minutes, so this does not wait for any:
    /// the next run has to find the jobs whose time comes meanwhile. A job that finds no free turn waits for a later run.
    pub async fn run_waiting_ai_jobs(&self) -> Result<QueueRun> {
        let exhausted = self.close_exhausted_jobs().await?;
        let now = Timestamp::now();
        let sql =
            format!("SELECT job_id FROM trip_ai_dispatch WHERE {DUE} AND attempts < {MAX_ATTEMPTS} ORDER BY created_at LIMIT {BATCH_SIZE}");
        let job_ids: Vec<String> = query_scalar(AssertSqlSafe(sql))
            .bind(now)
            .bind(now)
            .fetch_all(self.database())
            .await?;
        let waiting = job_ids.len();
        if waiting > 0 {
            let trip = self.clone();
            self.services.background.spawn("trip-ai-queue", async move {
                let trip = &trip;
                let run = async |job_id: String| {
                    trip.run_ai_job(&job_id).await;
                };
                stream::iter(job_ids).for_each_concurrent(MAX_RUNNING, run).await;
            });
        }
        Ok(QueueRun { exhausted, waiting })
    }

    /// Runs jobs again whose time has come, and those that found no free turn, until the server ends.
    pub async fn keep_ai_queue(&self, switches: &Switches) {
        let background = &self.services.background;
        while !background.is_closing() {
            let wait = if switches.mode(Domain::Trip).await == Mode::On {
                self.look_after_ai_queue().await.unwrap_or_else(|error| {
                    tracing::warn!(?error, "waiting AI jobs are late");
                    PAUSE
                })
            } else {
                LONGEST_SLEEP
            };
            select! {
                () = sleep(wait) => {}
                () = self.assistant.ended.notified() => {}
                _ = background.closed_at() => {}
            }
        }
    }

    /// Begins to run the jobs that are waiting, and tells after how long to look again.
    async fn look_after_ai_queue(&self) -> Result<Duration> {
        self.run_waiting_ai_jobs().await?;
        let next = query_scalar!(
            r#"SELECT MIN(CASE status WHEN 'queued' THEN created_at WHEN 'failed' THEN next_attempt_at ELSE lease_expires_at END)
                   AS "next: Timestamp"
               FROM trip_ai_dispatch WHERE status <> 'sent'"#
        );
        let next = next.fetch_one(self.database()).await?;
        Ok(next.map_or(LONGEST_SLEEP, |next| {
            let wait = (next - Timestamp::now()).to_std().unwrap_or_default();
            wait.clamp(PAUSE, LONGEST_SLEEP)
        }))
    }

    /// Counts what [`Self::run_waiting_ai_jobs`] would find now, without a limit.
    pub async fn count_waiting_ai_jobs(&self) -> Result<QueueRun> {
        let now = Timestamp::now();
        let count = async |condition: &str| -> Result<usize> {
            let sql = format!("SELECT COUNT(*) FROM trip_ai_dispatch WHERE {DUE} AND attempts {condition} {MAX_ATTEMPTS}");
            let count: i64 = query_scalar(AssertSqlSafe(sql))
                .bind(now)
                .bind(now)
                .fetch_one(self.database())
                .await?;
            Ok(usize::try_from(count).unwrap_or_default())
        };
        Ok(QueueRun {
            exhausted: count(">=").await?,
            waiting: count("<").await?,
        })
    }

    /// Queues a job again that has failed for good, so that nobody has to ask the same twice. Any other job stays as it is.
    pub async fn retry_ai_job(&self, user_id: &str, job_id: &str) -> Result<RetriedJob> {
        uuid(job_id)?;
        let job = query!(
            "SELECT conversation.user_id, conversation.trip_id, job.conversation_id FROM trip_ai_job AS job
             JOIN trip_ai_conversation AS conversation ON conversation.id = job.conversation_id WHERE job.id = ?",
            job_id
        );
        let job = job.fetch_optional(self.database()).await?.filter(|job| job.user_id == user_id);
        let job = job.ok_or_else(|| TripError::not_found("error.aiJobNotFound"))?;
        self.authorize(&job.trip_id, user_id, Level::View).await?;
        retry(async || {
            let mut transaction = self.database().begin().await?;
            lock_dispatch(&mut transaction, job_id).await?;
            let stored = query!(
                r#"SELECT status AS "status: JobStatus" FROM trip_ai_job WHERE id = ? FOR UPDATE"#,
                job_id
            );
            let stored = stored.fetch_optional(&mut *transaction).await?;
            if stored.is_none_or(|stored| stored.status != JobStatus::Failed) {
                return Ok(());
            }
            let now = Timestamp::now();
            query!(
                "UPDATE trip_ai_job SET status = 'queued', error = NULL, updated_at = ? WHERE id = ?",
                now,
                job_id
            )
            .execute(&mut *transaction)
            .await?;
            query!(
                "UPDATE trip_ai_dispatch
                 SET status = 'queued', attempts = 0, lease_id = NULL, lease_expires_at = NULL, next_attempt_at = NULL, last_error = NULL,
                     updated_at = ?
                 WHERE job_id = ?",
                now,
                job_id
            )
            .execute(&mut *transaction)
            .await?;
            Ok(transaction.commit().await?)
        })
        .await?;
        Ok(RetriedJob {
            job_id: job_id.to_owned(),
            conversation_id: job.conversation_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_rows_whose_time_has_come() {
        let now = Timestamp::now();
        let (before, after) = (Some(now - RETRY_DELAY), Some(now + RETRY_DELAY));
        for (status, lease_expires_at, next_attempt_at, expected) in [
            (DispatchStatus::Queued, None, None, true),
            (DispatchStatus::Failed, None, None, false),
            (DispatchStatus::Failed, None, after, false),
            (DispatchStatus::Failed, None, Some(now), true),
            (DispatchStatus::Sending, None, before, false),
            (DispatchStatus::Sending, after, None, false),
            (DispatchStatus::Sending, before, None, true),
            (DispatchStatus::Sent, before, before, false),
        ] {
            let dispatch = Dispatch {
                status,
                attempts: 0,
                lease_id: None,
                lease_expires_at,
                next_attempt_at,
            };
            assert_eq!(is_due(&dispatch, now), expected, "{status:?}");
        }
    }

    #[test]
    fn gives_up_at_once_where_another_run_ends_the_same_way() {
        for (error, expected) in [
            (Failure::KeyRequired.into(), 1),
            (Failure::KeyRejected.into(), 1),
            (Failure::ModelNotFound.into(), 1),
            (TripError::trip_not_found(), 1),
            (AppError::Forbidden.into(), 1),
            (TripError::worded(AppError::ServiceNotConfigured, "AI_NOT_CONFIGURED", ""), 1),
            (Failure::ProposalUnreadable.into(), 2),
            (Failure::JobFailed.into(), 2),
            (Failure::ProviderUnavailable.into(), 4),
            (Failure::ProviderTimeout.into(), 4),
            (sqlx::Error::PoolTimedOut.into(), 4),
        ] {
            assert_eq!(max_attempts(&error), expected, "{error:?}");
        }
    }
}
